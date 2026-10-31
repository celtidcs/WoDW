//! Memoria sensible fuera del archivo de intercambio.
//!
//! Lo sensible de WoDW no son unas pocas cadenas: es el texto, las imágenes y los medios de cada
//! página, más las copias que hacen egui, Arti y los decodificadores. Por eso se protege **toda**
//! la memoria del proceso, no una lista de búferes:
//!
//! - **Windows** ([`windows`]): el asignador global reparte la memoria desde bloques que se
//!   bloquean con `VirtualLock` una sola vez al pedirlos al sistema. Las páginas bloqueadas «are
//!   guaranteed not to be written to the pagefile while they are locked» (documentación de
//!   `VirtualLock`). El límite es el conjunto de trabajo mínimo, que se sube bajo demanda hasta un
//!   tope configurable.
//! - **Linux** ([`linux`]): `mlockall(MCL_CURRENT | MCL_FUTURE | MCL_ONFAULT)`, solo si
//!   `RLIMIT_MEMLOCK` alcanza para todo lo que el proceso puede llegar a usar; si no, el bloqueo
//!   haría fallar asignaciones y no se intenta ([`decidir_bloqueo_linux`]).
//!
//! Lo que esto **no** cubre (hibernación, memoria de la GPU, copias de otros procesos) está en
//! `documentacion/arquitectura.md`.
//!
//! Dentro del asignador global no se puede asignar memoria ni escribir en el registro: el estado
//! se guarda en atómicos y la sesión lo convierte en un aviso con [`tomar_aviso`].

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(windows)]
pub mod windows;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};

/// Bytes de un mebibyte.
pub const BYTES_POR_MIB: u64 = 1024 * 1024;

/// Código de salida del proceso que termina porque no pudo bloquear su memoria y su política es
/// [`AlAgotarCuota::Terminar`] (el Worker). Distinto del de terminación inmediata (3) para que el
/// Maestro lo distinga y lo anote como incidente.
pub const CODIGO_MEMORIA_NO_BLOQUEABLE: u32 = 4;

/// Qué hacer con un bloque de memoria que no se pudo bloquear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlAgotarCuota {
    /// Servirlo sin bloquear y marcar el estado degradado (el Maestro: el navegador no muere por
    /// esto, pero la sesión lo anota como incidente).
    ServirSinBloquear,
    /// Terminar el proceso con [`CODIGO_MEMORIA_NO_BLOQUEABLE`] (el Worker: es desechable y su
    /// muerte llega al Maestro como incidente).
    Terminar,
}

/// Política del bloqueo de memoria del proceso actual.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoliticaBloqueo {
    /// Si los bloques nuevos se bloquean (`[seguridad] bloquear_memoria`).
    pub activo: bool,
    /// Tope del conjunto de trabajo mínimo al que se puede subir para bloquear (bytes).
    pub tope_bytes: u64,
    /// Qué hacer si un bloque no se puede bloquear.
    pub al_agotar: AlAgotarCuota,
}

/// Tope por defecto antes de leer la configuración: el mismo que `[seguridad]
/// tope_memoria_bloqueada_mib` por defecto.
pub const TOPE_INICIAL_BYTES: u64 = 2048 * BYTES_POR_MIB;

const AL_AGOTAR_SERVIR: u8 = 0;
const AL_AGOTAR_TERMINAR: u8 = 1;

/// Estado compartido con el asignador (solo atómicos: no se puede asignar dentro).
pub(crate) struct EstadoBloqueo {
    pub(crate) activo: AtomicBool,
    pub(crate) tope_bytes: AtomicU64,
    pub(crate) al_agotar: AtomicU8,
    pub(crate) degradado: AtomicBool,
    pub(crate) ultimo_error: AtomicU32,
    pub(crate) aviso_entregado: AtomicBool,
}

pub(crate) static ESTADO: EstadoBloqueo = EstadoBloqueo {
    activo: AtomicBool::new(true),
    tope_bytes: AtomicU64::new(TOPE_INICIAL_BYTES),
    al_agotar: AtomicU8::new(AL_AGOTAR_SERVIR),
    degradado: AtomicBool::new(false),
    ultimo_error: AtomicU32::new(0),
    aviso_entregado: AtomicBool::new(false),
};

/// Aplica la política del proceso actual. Los bloques ya pedidos antes conservan su estado (los
/// del arranque, previos a leer la configuración, siguen bloqueados aunque `activo` sea falso).
pub fn configurar(politica: PoliticaBloqueo) {
    ESTADO.activo.store(politica.activo, Ordering::SeqCst);
    ESTADO
        .tope_bytes
        .store(politica.tope_bytes, Ordering::SeqCst);
    let al_agotar = match politica.al_agotar {
        AlAgotarCuota::ServirSinBloquear => AL_AGOTAR_SERVIR,
        AlAgotarCuota::Terminar => AL_AGOTAR_TERMINAR,
    };
    ESTADO.al_agotar.store(al_agotar, Ordering::SeqCst);
}

/// Aplica el bloqueo en el Maestro con la configuración leída: en Windows, la política de los
/// bloques nuevos (si no se puede bloquear uno, se sirve igualmente y se avisa); en Linux,
/// además, `mlockall` si el límite lo permite, y guarda el aviso del arranque si no.
pub fn aplicar_en_maestro(activo: bool, tope_mib: u64) {
    configurar(PoliticaBloqueo {
        activo,
        tope_bytes: tope_mib.saturating_mul(BYTES_POR_MIB),
        al_agotar: AlAgotarCuota::ServirSinBloquear,
    });
    #[cfg(target_os = "linux")]
    if activo {
        if let Some(aviso) = linux::bloquear_proceso(None) {
            guardar_aviso_arranque(aviso);
        }
    }
}

/// `true` si algún bloque se ha servido sin bloquear.
pub fn degradado() -> bool {
    ESTADO.degradado.load(Ordering::SeqCst)
}

/// Marca el estado degradado con el error del sistema que lo causó y aplica la política. Lo
/// llama el asignador: no asigna memoria.
pub(crate) fn notificar_fallo_bloqueo(codigo_error: u32) {
    ESTADO.ultimo_error.store(codigo_error, Ordering::SeqCst);
    ESTADO.degradado.store(true, Ordering::SeqCst);
    if ESTADO.al_agotar.load(Ordering::SeqCst) == AL_AGOTAR_TERMINAR {
        crate::seguridad::sin_volcados::terminar_con_codigo(CODIGO_MEMORIA_NO_BLOQUEABLE);
    }
}

/// Aviso para el registro de la sesión sobre el bloqueo de memoria.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AvisoBloqueo {
    /// Windows: algún bloque se sirvió sin bloquear (tope alcanzado o el sistema lo negó).
    Degradado {
        /// Código de error del sistema del último fallo.
        codigo_error: u32,
        /// Tope configurado, en MiB.
        tope_mib: u64,
    },
    /// Linux: no se bloquea porque `RLIMIT_MEMLOCK` no alcanza.
    LinuxSinBloqueo {
        /// Límite medido de memoria bloqueable (bytes; `None` = infinito).
        limite_bytes: Option<u64>,
        /// Intercambio detectado al arrancar.
        intercambio: Intercambio,
    },
    /// Linux: `mlockall` falló aunque el límite parecía bastar.
    LinuxFallo {
        /// `errno` de `mlockall`.
        errno: i32,
    },
}

impl AvisoBloqueo {
    /// Código de error si el aviso es un **fallo** del bloqueo (`mlockall` falló aunque el
    /// límite alcanzaba); `None` si solo dice que no se intentó (límite corto), que avisa el
    /// Maestro. Un proceso con [`AlAgotarCuota::Terminar`] termina ante el primero.
    pub fn codigo_fallo(&self) -> Option<u32> {
        match self {
            Self::LinuxFallo { errno } => Some(u32::try_from(*errno).unwrap_or(u32::MAX)),
            Self::Degradado { codigo_error, .. } => Some(*codigo_error),
            Self::LinuxSinBloqueo { .. } => None,
        }
    }

    /// `true` si es un incidente (riesgo real de que la memoria acabe en el disco); `false` si
    /// es solo informativo (sin intercambio en disco).
    pub fn es_incidente(&self) -> bool {
        !matches!(
            self,
            Self::LinuxSinBloqueo {
                intercambio: Intercambio::Ninguno | Intercambio::SoloZram,
                ..
            }
        )
    }
}

/// Aviso de Linux decidido al arrancar, guardado hasta que la sesión lo recoja.
static AVISO_ARRANQUE: std::sync::Mutex<Option<AvisoBloqueo>> = std::sync::Mutex::new(None);

/// Guarda el aviso del arranque (Linux) para que la sesión lo anote.
pub fn guardar_aviso_arranque(aviso: AvisoBloqueo) {
    if let Ok(mut hueco) = AVISO_ARRANQUE.lock() {
        *hueco = Some(aviso);
    }
}

/// Devuelve, una sola vez, el aviso pendiente: el del arranque si lo hay; si no, el de estado
/// degradado la primera vez que se detecta.
pub fn tomar_aviso() -> Option<AvisoBloqueo> {
    if let Some(aviso) = AVISO_ARRANQUE.lock().ok().and_then(|mut h| h.take()) {
        return Some(aviso);
    }
    if degradado() && !ESTADO.aviso_entregado.swap(true, Ordering::SeqCst) {
        return Some(AvisoBloqueo::Degradado {
            codigo_error: ESTADO.ultimo_error.load(Ordering::SeqCst),
            tope_mib: ESTADO.tope_bytes.load(Ordering::SeqCst) / BYTES_POR_MIB,
        });
    }
    None
}

/// Intercambio activo según `/proc/swaps`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intercambio {
    /// Ninguna zona de intercambio.
    Ninguno,
    /// Solo dispositivos `zram` (comprimidos en RAM, no tocan el disco).
    SoloZram,
    /// Alguna zona en disco (partición o archivo), o una que no se ha podido identificar.
    EnDisco,
}

/// Carpeta de los dispositivos en las rutas de `/proc/swaps`.
const CARPETA_DISPOSITIVOS: &str = "/dev/";
/// Prefijo del nombre de los dispositivos zram del núcleo (`zram0`, `zram1`…).
const PREFIJO_ZRAM: &str = "zram";

/// `true` si `ruta` es un dispositivo zram: exactamente `/dev/zramN` (N, uno o más dígitos)
/// **y** el núcleo lo confirma: `existe_en_sys_block("zramN")` (en el sistema real, que exista
/// `/sys/block/zramN`). Un archivo de intercambio con ese nombre en otra carpeta
/// (`/var/zram0`) no lo es aunque exista el dispositivo. Función pura: la comprobación del
/// sistema se inyecta.
pub fn es_dispositivo_zram(ruta: &str, existe_en_sys_block: impl Fn(&str) -> bool) -> bool {
    let Some(nombre) = ruta.strip_prefix(CARPETA_DISPOSITIVOS) else {
        return false;
    };
    let Some(numero) = nombre.strip_prefix(PREFIJO_ZRAM) else {
        return false;
    };
    if numero.is_empty() || !numero.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    existe_en_sys_block(nombre)
}

/// Clasifica el contenido de `/proc/swaps`. `es_zram` dice si una ruta es un dispositivo zram
/// (en el sistema real, [`es_dispositivo_zram`] contra `/sys/block`). Cualquier zona que
/// no se reconozca como zram cuenta como disco: se falla del lado seguro.
pub fn analizar_intercambio(proc_swaps: &str, es_zram: impl Fn(&str) -> bool) -> Intercambio {
    let mut zonas = proc_swaps
        .lines()
        .filter(|linea| !linea.starts_with("Filename"))
        .filter_map(|linea| linea.split_whitespace().next())
        .peekable();
    if zonas.peek().is_none() {
        return Intercambio::Ninguno;
    }
    if zonas.all(es_zram) {
        Intercambio::SoloZram
    } else {
        Intercambio::EnDisco
    }
}

/// Decisión del bloqueo en Linux.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionLinux {
    /// `mlockall` es seguro: el límite alcanza para todo lo que el proceso puede usar.
    Bloquear,
    /// No se bloquea; se avisa.
    NoBloquear,
}

/// Decide si bloquear en Linux. `limite_memlock` y `tope_proceso` son `None` si son infinitos.
/// Solo se bloquea si el límite es infinito o alcanza el tope de memoria del proceso; un proceso
/// sin tope solo con límite infinito. Con `MCL_FUTURE`, superar el límite haría fallar las
/// asignaciones (y el crecimiento de la pila daría SIGSEGV, `mlock(2)`).
pub fn decidir_bloqueo_linux(
    limite_memlock: Option<u64>,
    tope_proceso: Option<u64>,
) -> DecisionLinux {
    match (limite_memlock, tope_proceso) {
        (None, _) => DecisionLinux::Bloquear,
        (Some(limite), Some(tope)) if limite >= tope => DecisionLinux::Bloquear,
        _ => DecisionLinux::NoBloquear,
    }
}
