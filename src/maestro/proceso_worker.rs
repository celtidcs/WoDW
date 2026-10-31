//! Sub-Workers efímeros: un proceso confinado por recurso.
//!
//! El Maestro lanza el propio ejecutable en modo Worker, le entrega una orden,
//! espera la respuesta con un plazo y lo destruye. Si el proceso muere sin
//! responder, se informa del estado de salida para que el IDS distinga una
//! caída de una violación de seccomp.
//!
//! En Windows el Worker nace suspendido dentro de un AppContainer sin
//! capacidades (sin red) y de un Job Object, y solo entonces arranca
//! (módulo `worker::sandbox::appcontainer`). En Linux su propio confinamiento
//! (seccomp) le prohíbe crear sockets de red.

use crate::configuracion::ConfiguracionWorker;
use crate::error::{ErrorApp, Resultado};
use crate::ipc::mensajes::{OrdenWorker, RespuestaWorker};
use crate::ipc::CanalIpc;
use crate::maestro::medios::productor::CanalMedio;
use crate::maestro::navegacion::FuturoCaja;
use crate::seguridad::memoria_bloqueada::CODIGO_MEMORIA_NO_BLOQUEABLE;
use crate::worker::{
    ARGUMENTO_MODO_WORKER, ARGUMENTO_PARAMETROS_WORKER, ARGUMENTO_SIN_BLOQUEO_MEMORIA,
};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(target_os = "windows")]
use crate::worker::sandbox::appcontainer::{self, ProcesoAppContainer};
#[cfg(target_os = "windows")]
use crate::worker::sandbox::windows::JobObjectGuardian;
#[cfg(not(target_os = "windows"))]
use std::process::{ExitStatus, Stdio};
#[cfg(not(target_os = "windows"))]
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

/// Plazo para recoger el estado de salida de un Worker que cerró el canal.
const PLAZO_ESTADO_SALIDA: Duration = Duration::from_secs(2);

/// Extremo de lectura del canal con el Worker.
#[cfg(target_os = "windows")]
type Lector = tokio::fs::File;
/// Extremo de escritura del canal con el Worker.
#[cfg(target_os = "windows")]
type Escritor = tokio::fs::File;
/// Extremo de lectura del canal con el Worker.
#[cfg(not(target_os = "windows"))]
type Lector = ChildStdout;
/// Extremo de escritura del canal con el Worker.
#[cfg(not(target_os = "windows"))]
type Escritor = ChildStdin;

/// Proceso Worker en Windows: el AppContainer y el Job que lo contiene. El
/// orden de los campos importa: el proceso se destruye antes de cerrar el Job.
#[cfg(target_os = "windows")]
struct ProcesoWorker {
    proceso: ProcesoAppContainer,
    _job: JobObjectGuardian,
}

/// Proceso Worker en Linux.
#[cfg(not(target_os = "windows"))]
type ProcesoWorker = Child;

/// Subproceso Worker en ejecución.
pub struct SubWorker {
    hijo: ProcesoWorker,
    canal: CanalIpc<Lector, Escritor>,
}

impl SubWorker {
    /// Lanza `ejecutable` en modo Worker con `argumentos` (los de
    /// [`ProcesadorSubworker::argumentos`]).
    ///
    /// # Errors
    /// [`ErrorApp::Proceso`] si no se puede lanzar y [`ErrorApp::Sandbox`] si no
    /// se puede asignar al Job Object (en ese caso el proceso se destruye).
    pub fn lanzar(
        ejecutable: &Path,
        argumentos: &[&str],
        limite_respuesta: usize,
        limite_orden: usize,
        memoria_maxima_bytes: u64,
    ) -> Resultado<Self> {
        let (hijo, salida, entrada) = lanzar_proceso(ejecutable, argumentos, memoria_maxima_bytes)?;
        Ok(Self {
            hijo,
            canal: CanalIpc::con_limites(salida, entrada, limite_respuesta, limite_orden),
        })
    }

    /// Entrega `orden` y espera la respuesta como mucho `plazo`. Consume el Worker.
    ///
    /// # Errors
    /// [`ErrorApp::TiempoAgotado`] si no responde a tiempo,
    /// [`ErrorApp::WorkerTerminado`] si muere sin responder y los errores IPC.
    pub async fn procesar(
        mut self,
        orden: &OrdenWorker,
        plazo: Duration,
    ) -> Resultado<RespuestaWorker> {
        self.consultar(orden, plazo).await
    }

    /// Entrega `orden` y espera la respuesta como mucho `plazo`, sin consumir
    /// el Worker (para medios, que se piden por bloques al mismo Worker).
    ///
    /// # Errors
    /// Los mismos que [`Self::procesar`].
    pub async fn consultar(
        &mut self,
        orden: &OrdenWorker,
        plazo: Duration,
    ) -> Resultado<RespuestaWorker> {
        // Si el Worker muere mientras recibe la orden (p. ej. no pudo bloquear
        // su memoria), la escritura falla con la tubería rota: se informa de su
        // estado de salida, que dice la causa, en vez del error de la tubería.
        if let Err(error) = self.canal.enviar(orden).await {
            return Err(self.estado_si_murio().await.unwrap_or(error));
        }
        let recepcion = tokio::time::timeout(plazo, self.canal.recibir::<RespuestaWorker>())
            .await
            .map_err(|_| ErrorApp::TiempoAgotado {
                operacion: "procesamiento en el Worker",
                milisegundos: u64::try_from(plazo.as_millis()).unwrap_or(u64::MAX),
            })?;
        match recepcion {
            Ok(Some(respuesta)) => Ok(respuesta),
            Ok(None) | Err(_) => Err(self.terminacion_anomala().await),
        }
    }

    /// Construye el error a partir del estado de salida del proceso.
    async fn terminacion_anomala(&mut self) -> ErrorApp {
        self.estado_si_murio()
            .await
            .unwrap_or_else(sin_estado_de_salida)
    }

    /// Si el proceso termina antes de [`PLAZO_ESTADO_SALIDA`], el error con su
    /// estado de salida; si sigue vivo, `None`.
    #[cfg(not(target_os = "windows"))]
    async fn estado_si_murio(&mut self) -> Option<ErrorApp> {
        let estado = tokio::time::timeout(PLAZO_ESTADO_SALIDA, self.hijo.wait())
            .await
            .ok()?
            .ok()?;
        let detalle = match estado.code().and_then(|c| u32::try_from(c).ok()) {
            Some(CODIGO_MEMORIA_NO_BLOQUEABLE) => {
                detalle_codigo_salida(CODIGO_MEMORIA_NO_BLOQUEABLE)
            }
            _ => estado.to_string(),
        };
        Some(ErrorApp::WorkerTerminado {
            violacion_llamada_sistema: muerto_por_seccomp(estado),
            detalle,
        })
    }

    /// Si el proceso termina antes de [`PLAZO_ESTADO_SALIDA`], el error con su
    /// código de salida; si sigue vivo, `None`.
    #[cfg(target_os = "windows")]
    async fn estado_si_murio(&mut self) -> Option<ErrorApp> {
        /// Intervalo de sondeo del código de salida (sin bloquear el runtime).
        const SONDEO: Duration = Duration::from_millis(10);
        let limite = tokio::time::Instant::now() + PLAZO_ESTADO_SALIDA;
        while tokio::time::Instant::now() < limite {
            if let Some(codigo) = self.hijo.proceso.esperar(0) {
                return Some(ErrorApp::WorkerTerminado {
                    violacion_llamada_sistema: false,
                    detalle: detalle_codigo_salida(codigo),
                });
            }
            tokio::time::sleep(SONDEO).await;
        }
        None
    }
}

/// Argumentos de línea de órdenes del Worker.
fn argumentos_worker(parametros: &str, bloquear_memoria: bool) -> Vec<&str> {
    let mut argumentos = vec![
        ARGUMENTO_MODO_WORKER,
        ARGUMENTO_PARAMETROS_WORKER,
        parametros,
    ];
    if !bloquear_memoria {
        argumentos.push(ARGUMENTO_SIN_BLOQUEO_MEMORIA);
    }
    argumentos
}

/// Detalle legible del código de salida de un Worker muerto sin responder.
pub fn detalle_codigo_salida(codigo: u32) -> String {
    if codigo == CODIGO_MEMORIA_NO_BLOQUEABLE {
        return format!("código de salida {codigo:#x}: no pudo bloquear su memoria");
    }
    format!("código de salida {codigo:#x}")
}

/// Error de un Worker que cerró el canal sin dejar estado de salida.
fn sin_estado_de_salida() -> ErrorApp {
    ErrorApp::WorkerTerminado {
        violacion_llamada_sistema: false,
        detalle: "canal cerrado sin estado de salida".to_string(),
    }
}

/// Lanza el Worker en Linux con tuberías propias.
#[cfg(not(target_os = "windows"))]
fn lanzar_proceso(
    ejecutable: &Path,
    argumentos: &[&str],
    _memoria_maxima_bytes: u64,
) -> Resultado<(ProcesoWorker, Lector, Escritor)> {
    // En Linux el Worker se limita a sí mismo (RLIMIT_AS) al confinarse.
    let mut hijo = Command::new(ejecutable)
        .args(argumentos)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| ErrorApp::Proceso(format!("no se pudo lanzar el Worker: {e}")))?;
    let (Some(entrada), Some(salida)) = (hijo.stdin.take(), hijo.stdout.take()) else {
        return Err(ErrorApp::Proceso(
            "el Worker no expone stdin/stdout".to_string(),
        ));
    };
    Ok((hijo, salida, entrada))
}

/// Lanza el Worker en Windows: AppContainer sin red, dentro de un Job Object.
#[cfg(target_os = "windows")]
fn lanzar_proceso(
    ejecutable: &Path,
    argumentos: &[&str],
    memoria_maxima_bytes: u64,
) -> Resultado<(ProcesoWorker, Lector, Escritor)> {
    let job = JobObjectGuardian::nuevo(memoria_maxima_bytes)?;
    let mut proceso = appcontainer::lanzar(ejecutable, argumentos, &job)?;
    let (Some(entrada), Some(salida)) = (proceso.tomar_entrada(), proceso.tomar_salida()) else {
        return Err(ErrorApp::Proceso(
            "el Worker no expone stdin/stdout".to_string(),
        ));
    };
    Ok((
        ProcesoWorker { proceso, _job: job },
        tokio::fs::File::from_std(salida),
        tokio::fs::File::from_std(entrada),
    ))
}

/// `true` si el proceso murió por SIGSYS (acción `KillProcess` de seccomp).
#[cfg(all(unix, not(target_os = "windows")))]
fn muerto_por_seccomp(estado: ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    estado.signal() == Some(libc::SIGSYS)
}

/// Sin seccomp fuera de Unix.
#[cfg(not(any(unix, target_os = "windows")))]
fn muerto_por_seccomp(_estado: ExitStatus) -> bool {
    false
}

/// Nombre del ejecutable del Worker, sin la extensión del sistema.
pub const NOMBRE_EJECUTABLE_WORKER: &str = "wodw-worker";

/// Ruta donde debe estar el Worker: en la misma carpeta que `maestro`.
pub fn ruta_worker_junto_a(maestro: &Path) -> PathBuf {
    maestro.with_file_name(format!(
        "{NOMBRE_EJECUTABLE_WORKER}{}",
        std::env::consts::EXE_SUFFIX
    ))
}

/// Localiza el Worker junto al ejecutable del Maestro. Solo se acepta ese:
/// nunca se busca en el `PATH` ni se usa el propio Maestro como Worker.
///
/// # Errors
/// [`ErrorApp::Proceso`] si no existe, con su ruta y cómo resolverlo.
pub fn localizar_worker(maestro: &Path) -> Resultado<PathBuf> {
    let ruta = ruta_worker_junto_a(maestro);
    if ruta.is_file() {
        return Ok(ruta);
    }
    Err(ErrorApp::Proceso(format!(
        "falta {}: es el proceso aislado que abre las páginas y tiene que estar en la misma          carpeta que WoDW. Vuelve a descomprimir la descarga completa.",
        ruta.display()
    )))
}

/// Ejecuta órdenes en sub-Workers efímeros confinados.
#[derive(Debug, Clone)]
pub struct ProcesadorSubworker {
    ejecutable: PathBuf,
    parametros: String,
    configuracion: ConfiguracionWorker,
    bloquear_memoria: bool,
}

impl ProcesadorSubworker {
    /// Crea el procesador con el ejecutable de WoDW y su configuración de Worker.
    ///
    /// # Errors
    /// [`ErrorApp::Configuracion`] si la configuración no se puede serializar y
    /// [`ErrorApp::Sandbox`] si no se puede preparar el AppContainer.
    /// En Windows concede además al AppContainer de los Workers permiso para
    /// ejecutar `ejecutable`; si no se puede (por ejemplo, en una unidad sin
    /// permisos de Windows), falla: ningún Worker se ejecuta sin aislamiento.
    pub fn nuevo(ejecutable: PathBuf, configuracion: ConfiguracionWorker) -> Resultado<Self> {
        #[cfg(target_os = "windows")]
        appcontainer::preparar(&ejecutable)?;
        let parametros = toml::to_string(&configuracion).map_err(|e| ErrorApp::Configuracion {
            campo: "worker".to_string(),
            motivo: e.to_string(),
        })?;
        Ok(Self {
            ejecutable,
            parametros,
            configuracion,
            bloquear_memoria: true,
        })
    }

    /// Fija si los Workers bloquean su memoria (`[seguridad] bloquear_memoria`;
    /// por defecto, sí).
    pub fn con_bloqueo_memoria(mut self, activo: bool) -> Self {
        self.bloquear_memoria = activo;
        self
    }

    /// Procesa una orden en un Worker nuevo que se destruye al terminar.
    ///
    /// # Errors
    /// Los de [`SubWorker::lanzar`] y [`SubWorker::procesar`].
    pub async fn procesar(&self, orden: &OrdenWorker) -> Resultado<RespuestaWorker> {
        self.lanzar()?.procesar(orden, self.plazo()).await
    }

    /// Lanza un Worker dedicado a un medio: vive mientras dure la reproducción
    /// y se destruye al soltar el canal.
    ///
    /// # Errors
    /// Los de [`SubWorker::lanzar`].
    pub fn canal_medio(&self) -> Resultado<CanalSubworker> {
        Ok(CanalSubworker {
            worker: self.lanzar()?,
            plazo: self.plazo(),
        })
    }

    /// Plazo de cada respuesta del Worker.
    fn plazo(&self) -> Duration {
        Duration::from_millis(self.configuracion.tiempo_espera_ms)
    }

    /// Lanza un Worker nuevo.
    fn lanzar(&self) -> Resultado<SubWorker> {
        SubWorker::lanzar(
            &self.ejecutable,
            &self.argumentos(),
            self.configuracion.limite_mensaje_ipc_bytes,
            self.configuracion.limite_orden_ipc_bytes,
            self.configuracion.memoria_maxima_worker_bytes,
        )
    }

    /// Argumentos de línea de órdenes con los que se lanza cada Worker.
    pub fn argumentos(&self) -> Vec<&str> {
        argumentos_worker(&self.parametros, self.bloquear_memoria)
    }
}

/// Canal con un Worker dedicado a un medio.
pub struct CanalSubworker {
    worker: SubWorker,
    plazo: Duration,
}

impl CanalMedio for CanalSubworker {
    fn pedir<'a>(
        &'a mut self,
        orden: &'a OrdenWorker,
    ) -> FuturoCaja<'a, Resultado<RespuestaWorker>> {
        Box::pin(self.worker.consultar(orden, self.plazo))
    }
}
