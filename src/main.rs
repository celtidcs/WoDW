//! WoDW - Waves on Dark Web.
//! Punto de entrada del ejecutable de escritorio para Windows y Linux.
//!
//! Es el Maestro (interfaz y red). Los recursos descargados los procesa el
//! ejecutable aparte `wodw-worker`, que debe estar junto a este.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// En Windows, programa de ventana: sin consola junto a la interfaz.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;
use wodw::configuracion::ConfiguracionWodw;
use wodw::maestro::iniciar_sesion;
use wodw::maestro::proceso_worker::localizar_worker;
use wodw::maestro::red::carpeta_efimera::preparar_sin_rastro_junto_al_programa;
use wodw::seguridad::salida_inmediata;
use wodw::seguridad::sin_cache_grafica::desactivar_caches_de_sombreadores;
use wodw::seguridad::sin_volcados::{impedir_volcados, AsignadorSinVolcado};
use wodw::seguridad::{hibernacion, memoria_bloqueada};
use wodw::ui::{self, textos, VentanaPrincipal};

/// Asignador que, si se agota la memoria, termina sin volcado (ver
/// `seguridad::sin_volcados`).
#[global_allocator]
static ASIGNADOR: AsignadorSinVolcado = AsignadorSinVolcado;

fn main() -> ExitCode {
    impedir_volcados();
    // Antes de crear hilos y de abrir la ventana (ver el módulo).
    desactivar_caches_de_sombreadores();
    let argumentos: Vec<String> = std::env::args().collect();
    if wodw::inspeccion::pedida(&argumentos) {
        return wodw::inspeccion::ejecutar(&argumentos);
    }
    let resultado = ejecutar_maestro(&argumentos);
    // Cierre normal: se borra el perfil vacío del AppContainer de los Workers.
    #[cfg(windows)]
    wodw::worker::sandbox::appcontainer::borrar_perfil();
    match resultado {
        Ok(()) => ExitCode::SUCCESS,
        Err(mensaje) => {
            ui::error_arranque::mostrar(&mensaje);
            ExitCode::FAILURE
        }
    }
}

/// Carga la configuración, arranca la sesión en segundo plano y abre la ventana.
fn ejecutar_maestro(argumentos: &[String]) -> Result<(), String> {
    tracing_subscriber::fmt::init();
    let mut cfg = ConfiguracionWodw::cargar(argumentos).map_err(|e| e.to_string())?;
    // Antes de abrir nada sensible: la memoria del Maestro fuera del intercambio.
    memoria_bloqueada::aplicar_en_maestro(
        cfg.seguridad.bloquear_memoria,
        cfg.seguridad.tope_memoria_bloqueada_mib,
    );
    // El bloqueo no cubre la hibernación: si el equipo puede hibernar, se avisa.
    hibernacion::preparar_aviso(
        cfg.seguridad.bloquear_memoria,
        hibernacion::hibernacion_actual(),
    );
    // Vive hasta el final de la función: al soltarla, tras cerrar la ventana y
    // la sesión, se borra la carpeta sin rastro de Tor. Cuelga de la carpeta
    // del ejecutable, no de la temporal del sistema: WoDW es portable.
    let _sin_rastro = preparar_sin_rastro_junto_al_programa(&mut cfg.tor)
        .map_err(|e| format!("no se pudo preparar la carpeta sin rastro: {e}"))?;
    let maestro = std::env::current_exe().map_err(|e| e.to_string())?;
    let ejecutable = localizar_worker(&maestro).map_err(|e| e.to_string())?;
    let opciones = ui::crear_opciones_nativas_seguras(&cfg.interfaz, &textos::titulo_ventana());
    #[cfg(target_os = "linux")]
    ui::requisitos_linux::comprobar_bibliotecas_ventana()?;
    eframe::run_native(
        &textos::titulo_ventana(),
        opciones,
        Box::new(move |contexto| {
            ui::fuentes::instalar(&contexto.egui_ctx);
            let res_anticaptura =
                ui::anticaptura::configurar_anti_captura(contexto, &cfg.seguridad);
            let repintar = contexto.egui_ctx.clone();
            let sesion =
                iniciar_sesion(cfg.clone(), ejecutable, move || repintar.request_repaint())
                    .map_err(|e| tracing::error!(error = %e, "sesión de red no disponible"))
                    .ok();
            let mut ventana = VentanaPrincipal::nueva(cfg, sesion, Box::new(|| salida_inmediata()));
            ventana.anotar_resultado_anti_captura(res_anticaptura);
            Ok(Box::new(ventana))
        }),
    )
    .map_err(|e| format!("no se pudo iniciar la interfaz gráfica: {e}"))
}
