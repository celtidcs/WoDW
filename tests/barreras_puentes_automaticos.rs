//! Si el usuario no ha elegido puentes, WoDW prueba directo, luego
//! Snowflake y luego obfs4, cada intento con un plazo, sin reiniciar. Sin red:
//! el plan es puro, el recorrido se prueba con un cliente simulado y el reloj
//! de Tokio en pausa, y el cambio de puentes sobre el cliente de Arti creado
//! pero sin arrancar.

use std::cell::RefCell;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use wodw::configuracion::PuentesIntegrados;
use wodw::configuracion::{ConfiguracionRedHttp, ConfiguracionTor, ConfiguracionWodw};
use wodw::error::{ErrorApp, Resultado};
use wodw::maestro::red::plan_arranque::{
    recorrer_plan, ArranquePorVias, PlanArranque, ViaConexion,
};
use wodw::maestro::red::ClienteTor;

/// Línea de puente obfs4 con formato válido (documentación, no un puente real).
const PUENTE_PROPIO: &str =
    "obfs4 192.0.2.1:443 0123456789ABCDEF0123456789ABCDEF01234567 cert=AAAA iat-mode=0";

// ---------------------------------------------------------------- (a) plan

#[test]
fn sin_eleccion_del_usuario_el_plan_es_directo_snowflake_obfs4_con_plazo() {
    let tor = ConfiguracionTor::default();
    assert!(tor.puentes_automaticos, "automático por defecto");
    let plan = PlanArranque::desde_configuracion(&tor);
    assert_eq!(
        plan.vias(),
        [
            ViaConexion::Directa,
            ViaConexion::Snowflake,
            ViaConexion::Obfs4
        ]
    );
    assert_eq!(plan.plazo_por_intento(), Some(Duration::from_secs(60)));
    let lento = ConfiguracionTor {
        segundos_por_intento: 7,
        ..Default::default()
    };
    assert_eq!(
        PlanArranque::desde_configuracion(&lento).plazo_por_intento(),
        Some(Duration::from_secs(7))
    );
}

#[test]
fn una_eleccion_explicita_deja_un_unico_intento_sin_plazo() {
    let casos = [
        (
            ConfiguracionTor {
                puentes_integrados: PuentesIntegrados::Obfs4,
                ..Default::default()
            },
            ViaConexion::Obfs4,
        ),
        (
            ConfiguracionTor {
                puentes_integrados: PuentesIntegrados::Snowflake,
                ..Default::default()
            },
            ViaConexion::Snowflake,
        ),
        (
            ConfiguracionTor {
                puentes: vec![PUENTE_PROPIO.to_string()],
                ..Default::default()
            },
            ViaConexion::PuentesPropios,
        ),
        (
            ConfiguracionTor {
                puentes_automaticos: false,
                ..Default::default()
            },
            ViaConexion::Directa,
        ),
    ];
    for (tor, via) in casos {
        let plan = PlanArranque::desde_configuracion(&tor);
        assert_eq!(plan.vias(), [via], "{tor:?}");
        // Quien eligió no pierde la conexión por un plazo: Tor tarda lo que tarde.
        assert_eq!(plan.plazo_por_intento(), None, "{tor:?}");
    }
}

#[test]
fn un_plazo_cero_se_rechaza_al_cargar() {
    let error =
        ConfiguracionWodw::desde_texto("[tor]\nsegundos_por_intento = 0\n").expect_err("plazo 0");
    assert!(
        error.to_string().contains("segundos_por_intento"),
        "{error}"
    );
    // Calibración: el mismo texto con 1 se acepta.
    ConfiguracionWodw::desde_texto("[tor]\nsegundos_por_intento = 1\n").expect("plazo 1");
}

// ------------------------------------------------------- (c) recorrido

/// Cómo responde el cliente simulado a un arranque.
#[derive(Clone, Copy)]
enum Respuesta {
    /// Conecta tras esa espera.
    ConectaTras(Duration),
    /// Falla al momento.
    Falla,
    /// No termina nunca (bloqueado en la red).
    Nunca,
}

/// Cliente simulado que se comporta como Arti: un arranque en curso sigue con
/// los puentes nuevos si se cambian (sin empezar de cero) y responde según los
/// puentes puestos en cada momento. Anota los cambios y los arranques.
struct Simulado {
    puentes: tokio::sync::watch::Sender<PuentesIntegrados>,
    cambios: Mutex<Vec<PuentesIntegrados>>,
    arranques: AtomicUsize,
    respuesta: fn(PuentesIntegrados) -> Respuesta,
    /// Puentes cuyo cambio falla (como si faltara lyrebird).
    sin_programa: Option<PuentesIntegrados>,
}

impl Simulado {
    fn nuevo(respuesta: fn(PuentesIntegrados) -> Respuesta) -> Self {
        Self {
            puentes: tokio::sync::watch::Sender::new(PuentesIntegrados::Ninguno),
            cambios: Mutex::new(Vec::new()),
            arranques: AtomicUsize::new(0),
            respuesta,
            sin_programa: None,
        }
    }

    fn cambios(&self) -> Vec<PuentesIntegrados> {
        self.cambios.lock().expect("cambios").clone()
    }

    fn arranques(&self) -> usize {
        self.arranques.load(Ordering::SeqCst)
    }
}

impl ArranquePorVias for Simulado {
    fn cambiar_puentes(&self, tipo: PuentesIntegrados) -> Resultado<()> {
        self.cambios.lock().expect("cambios").push(tipo);
        if self.sin_programa == Some(tipo) {
            return Err(ErrorApp::CircuitoTor("falta lyrebird".to_string()));
        }
        self.puentes.send_replace(tipo);
        Ok(())
    }

    fn arrancar(&self) -> impl Future<Output = Resultado<()>> + Send {
        self.arranques.fetch_add(1, Ordering::SeqCst);
        let mut puentes = self.puentes.subscribe();
        let respuesta = self.respuesta;
        async move {
            loop {
                let actuales = *puentes.borrow_and_update();
                // Cada cambio de puentes vuelve a empezar la espera de esa vía.
                match respuesta(actuales) {
                    Respuesta::Falla => return Err(ErrorApp::RedArti("rechazado".to_string())),
                    Respuesta::Nunca => {
                        if puentes.changed().await.is_err() {
                            std::future::pending::<()>().await;
                        }
                    }
                    Respuesta::ConectaTras(espera) => {
                        tokio::select! {
                            () = tokio::time::sleep(espera) => return Ok(()),
                            cambio = puentes.changed() => {
                                if cambio.is_err() {
                                    std::future::pending::<()>().await;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn plan_automatico(segundos: u64) -> PlanArranque {
    PlanArranque::desde_configuracion(&ConfiguracionTor {
        segundos_por_intento: segundos,
        ..Default::default()
    })
}

/// Tope del recorrido en el reloj simulado: muy por encima de cualquier plan
/// de las pruebas, para que un recorrido que se cuelga (por ejemplo, un intento
/// sin plazo que no termina) dé rojo en vez de dejar la prueba esperando.
const TOPE_RECORRIDO: Duration = Duration::from_secs(24 * 60 * 60);

/// Recorre `plan` y devuelve el resultado, las vías anunciadas y el tiempo
/// (de Tokio, en pausa) que ha pasado.
async fn recorrer(
    cliente: &Simulado,
    plan: &PlanArranque,
) -> (
    Result<ViaConexion, Vec<wodw::maestro::red::plan_arranque::FalloIntento>>,
    Vec<ViaConexion>,
    Duration,
) {
    let anunciadas = RefCell::new(Vec::new());
    let inicio = tokio::time::Instant::now();
    let resultado = tokio::time::timeout(
        TOPE_RECORRIDO,
        recorrer_plan(cliente, plan, |via| anunciadas.borrow_mut().push(via)),
    )
    .await
    .expect("el recorrido se ha colgado");
    (resultado, anunciadas.into_inner(), inicio.elapsed())
}

#[tokio::test(start_paused = true)]
async fn si_el_directo_no_llega_a_tiempo_pasa_a_snowflake() {
    let cliente = Simulado::nuevo(|p| match p {
        PuentesIntegrados::Ninguno => Respuesta::Nunca,
        _ => Respuesta::ConectaTras(Duration::from_secs(5)),
    });
    let (resultado, anunciadas, pasado) = recorrer(&cliente, &plan_automatico(60)).await;
    assert_eq!(resultado, Ok(ViaConexion::Snowflake));
    assert_eq!(anunciadas, [ViaConexion::Directa, ViaConexion::Snowflake]);
    assert_eq!(cliente.cambios(), [PuentesIntegrados::Snowflake]);
    // 60 s de plazo agotado más 5 s de Snowflake: el plazo se respeta.
    assert_eq!(pasado, Duration::from_secs(65));
    // El arranque no se abandona al agotarse el plazo: Arti soltaría el
    // cerrojo de su estado y ya no dejaría poner puentes.
    assert_eq!(cliente.arranques(), 1, "el arranque se reinició");
}

#[tokio::test(start_paused = true)]
async fn si_el_directo_conecta_no_se_tocan_los_puentes() {
    let cliente = Simulado::nuevo(|_| Respuesta::ConectaTras(Duration::from_secs(59)));
    let (resultado, anunciadas, _) = recorrer(&cliente, &plan_automatico(60)).await;
    assert_eq!(resultado, Ok(ViaConexion::Directa));
    assert_eq!(anunciadas, [ViaConexion::Directa]);
    assert!(cliente.cambios().is_empty());
}

#[tokio::test(start_paused = true)]
async fn un_fallo_inmediato_tambien_pasa_a_la_siguiente() {
    let cliente = Simulado::nuevo(|p| match p {
        PuentesIntegrados::Obfs4 => Respuesta::ConectaTras(Duration::from_secs(1)),
        _ => Respuesta::Falla,
    });
    let (resultado, anunciadas, pasado) = recorrer(&cliente, &plan_automatico(60)).await;
    assert_eq!(resultado, Ok(ViaConexion::Obfs4));
    assert_eq!(
        anunciadas,
        [
            ViaConexion::Directa,
            ViaConexion::Snowflake,
            ViaConexion::Obfs4
        ]
    );
    assert_eq!(
        pasado,
        Duration::from_secs(1),
        "un fallo no espera el plazo"
    );
    // Cada arranque fallido se sustituye por otro para la vía siguiente.
    assert_eq!(cliente.arranques(), 3);
}

#[tokio::test(start_paused = true)]
async fn si_falta_el_programa_de_una_via_se_salta_a_la_siguiente() {
    let mut cliente = Simulado::nuevo(|p| match p {
        PuentesIntegrados::Obfs4 => Respuesta::ConectaTras(Duration::from_secs(1)),
        _ => Respuesta::Nunca,
    });
    cliente.sin_programa = Some(PuentesIntegrados::Snowflake);
    let (resultado, anunciadas, _) = recorrer(&cliente, &plan_automatico(60)).await;
    assert_eq!(resultado, Ok(ViaConexion::Obfs4));
    // Snowflake no se anuncia: ni siquiera se ha podido probar.
    assert_eq!(anunciadas, [ViaConexion::Directa, ViaConexion::Obfs4]);
    assert_eq!(
        cliente.cambios(),
        [PuentesIntegrados::Snowflake, PuentesIntegrados::Obfs4]
    );
}

#[tokio::test(start_paused = true)]
async fn si_fallan_todas_el_error_dice_lo_que_se_ha_probado() {
    let cliente = Simulado::nuevo(|p| match p {
        PuentesIntegrados::Snowflake => Respuesta::Falla,
        _ => Respuesta::Nunca,
    });
    let (resultado, _, pasado) = recorrer(&cliente, &plan_automatico(60)).await;
    let fallos = resultado.expect_err("todas fallan");
    let vias: Vec<ViaConexion> = fallos.iter().map(|f| f.via).collect();
    assert_eq!(
        vias,
        [
            ViaConexion::Directa,
            ViaConexion::Snowflake,
            ViaConexion::Obfs4
        ]
    );
    assert!(fallos.iter().all(|f| !f.motivo.is_empty()));
    assert!(fallos[1].motivo.contains("rechazado"), "{:?}", fallos[1]);
    // Dos plazos agotados (directo y obfs4) y un fallo inmediato.
    assert_eq!(pasado, Duration::from_secs(120));
}

#[tokio::test(start_paused = true)]
async fn con_eleccion_explicita_se_espera_sin_plazo_y_sin_cambiar_puentes() {
    let cliente = Simulado::nuevo(|_| Respuesta::ConectaTras(Duration::from_secs(10_000)));
    let plan = PlanArranque::desde_configuracion(&ConfiguracionTor {
        puentes_integrados: PuentesIntegrados::Obfs4,
        ..Default::default()
    });
    let (resultado, anunciadas, _) = recorrer(&cliente, &plan).await;
    assert_eq!(resultado, Ok(ViaConexion::Obfs4));
    assert_eq!(anunciadas, [ViaConexion::Obfs4]);
    assert!(
        cliente.cambios().is_empty(),
        "la elección del usuario no se toca"
    );
}

// -------------------------------------- (b) cambio real de puentes en Arti

/// Carpeta propia con un `transportes/lyrebird` falso (Arti solo lo lanza al
/// conectar; para cambiar la configuración basta con que exista) y las
/// carpetas de Arti. Se borra al soltarla, también si la prueba cae.
struct Carpeta(PathBuf);

impl Drop for Carpeta {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn carpeta(nombre: &str, con_lyrebird: bool) -> Carpeta {
    let ruta = std::env::temp_dir().join(format!(
        "wodw-prueba-puentes-{nombre}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&ruta);
    let transportes = ruta.join("transportes");
    std::fs::create_dir_all(&transportes).expect("carpeta");
    if con_lyrebird {
        let programa = transportes.join(format!("lyrebird{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(programa, b"").expect("lyrebird falso");
    }
    Carpeta(ruta)
}

fn cliente_en(carpeta: &Path) -> ClienteTor {
    let tor = ConfiguracionTor {
        ruta_estado: Some(carpeta.join("estado")),
        ruta_cache: Some(carpeta.join("cache")),
        ..Default::default()
    };
    ClienteTor::nuevo_sin_arranque_en(&tor, ConfiguracionRedHttp::default(), carpeta)
        .expect("cliente sin arrancar")
}

#[tokio::test]
async fn el_cliente_creado_acepta_cambiar_entre_las_tres_vias() {
    let base = carpeta("tres", true);
    let cliente = cliente_en(&base.0);
    for tipo in [
        PuentesIntegrados::Snowflake,
        PuentesIntegrados::Obfs4,
        PuentesIntegrados::Ninguno,
    ] {
        cliente
            .cambiar_puentes(tipo)
            .unwrap_or_else(|e| panic!("{tipo:?}: {e}"));
    }
}

#[tokio::test]
async fn sin_lyrebird_cambiar_a_puentes_falla_con_aviso() {
    let base = carpeta("sin-lyrebird", false);
    let cliente = cliente_en(&base.0);
    let error = cliente
        .cambiar_puentes(PuentesIntegrados::Snowflake)
        .expect_err("sin lyrebird");
    assert!(matches!(error, ErrorApp::CircuitoTor(_)), "{error}");
    assert!(error.to_string().contains("lyrebird"), "{error}");
    // Calibración: volver a directo no necesita programa.
    cliente
        .cambiar_puentes(PuentesIntegrados::Ninguno)
        .expect("directo");
}

// ------------------------------------------------------ barra de estado

#[test]
fn la_barra_de_estado_dice_que_se_prueba_y_que_se_ha_probado() {
    use wodw::maestro::red::plan_arranque::FalloIntento;
    use wodw::maestro::sesion::EstadoTor;
    use wodw::ui::textos::{estado_tor, nombre_via};
    let conectando = estado_tor(&EstadoTor::Conectando {
        fraccion: 0.5,
        via: ViaConexion::Snowflake,
    });
    assert!(
        conectando.contains(nombre_via(ViaConexion::Snowflake)),
        "{conectando}"
    );
    let fallos: Vec<FalloIntento> = [
        ViaConexion::Directa,
        ViaConexion::Snowflake,
        ViaConexion::Obfs4,
    ]
    .into_iter()
    .map(|via| FalloIntento {
        via,
        motivo: format!("motivo-{via:?}"),
    })
    .collect();
    let error = estado_tor(&EstadoTor::Error(fallos.clone()));
    for fallo in &fallos {
        assert!(error.contains(nombre_via(fallo.via)), "{error}");
        assert!(error.contains(&fallo.motivo), "{error}");
    }
}
