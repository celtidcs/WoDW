//! Barreras del reintento único nada más arrancar Tor (D-12).
//!
//! Con obfs4, Arti se declara listo antes de poder abrir circuitos hacia
//! servicios onion. WoDW reintenta **una vez** la conexión que falla por eso,
//! solo dentro de la ventana configurada tras el arranque correcto. Nada de
//! esto necesita red: la decisión es pura y el bucle se prueba con una
//! conexión simulada que cuenta sus llamadas.

use std::cell::Cell;
use std::time::Duration;
use wodw::configuracion::{ConfiguracionRedHttp, ConfiguracionWodw};
use wodw::maestro::red::reintento::{
    conectar_con_reintento, FalloConexion, PoliticaReintento, ERROR_CIRCUITO_ONION,
};

/// Mensaje real de Arti 0.47 para la falta de circuito onion (dirección acortada).
const ERROR_REAL: &str = "Failed to obtain hidden service circuit to [scrubbed].onion";
/// Otro error de Arti que no debe reintentarse.
const OTRO_ERROR: &str = "Onion Service not found";

fn politica(ventana_s: u64) -> PoliticaReintento {
    PoliticaReintento {
        ventana: Duration::from_secs(ventana_s),
        pausa: Duration::from_secs(10),
    }
}

/// Ejecuta el bucle con una conexión simulada que devuelve, por orden, los
/// fallos de `fallos` y después éxito. Devuelve (llamadas, resultado, pausas).
fn ejecutar(
    politica: PoliticaReintento,
    desde_arranque: Option<Duration>,
    fallos: &[FalloConexion<&'static str>],
) -> (usize, Result<u32, String>, Vec<Duration>) {
    let llamadas = Cell::new(0usize);
    let pausas = std::cell::RefCell::new(Vec::new());
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    let resultado = rt.block_on(conectar_con_reintento(
        politica,
        || desde_arranque,
        || {
            let n = llamadas.get();
            llamadas.set(n + 1);
            let salida = match fallos.get(n) {
                Some(FalloConexion::TiempoAgotado) => Err(FalloConexion::TiempoAgotado),
                Some(FalloConexion::Arti(e)) => Err(FalloConexion::Arti(*e)),
                None => Ok(7u32),
            };
            async move { salida }
        },
        |pausa| {
            pausas.borrow_mut().push(pausa);
            async {}
        },
    ));
    let resultado = resultado.map_err(|f| match f {
        FalloConexion::TiempoAgotado => "tiempo agotado".to_string(),
        FalloConexion::Arti(e) => e.to_string(),
    });
    (llamadas.get(), resultado, pausas.into_inner())
}

#[test]
fn el_mensaje_reconocido_es_el_de_arti() {
    assert!(ERROR_REAL.contains(ERROR_CIRCUITO_ONION));
}

#[test]
fn se_reintenta_solo_con_las_tres_condiciones() {
    let p = politica(60);
    let dentro = Some(Duration::from_secs(5));
    assert!(
        p.debe_reintentar(ERROR_REAL, dentro, 0),
        "las tres condiciones"
    );
    assert!(!p.debe_reintentar(OTRO_ERROR, dentro, 0), "otro error");
    assert!(
        !p.debe_reintentar(ERROR_REAL, Some(Duration::from_secs(61)), 0),
        "fuera de la ventana"
    );
    assert!(
        !p.debe_reintentar(ERROR_REAL, None, 0),
        "sin arranque correcto"
    );
    assert!(!p.debe_reintentar(ERROR_REAL, dentro, 1), "ya reintentado");
    assert!(
        p.debe_reintentar(ERROR_REAL, Some(Duration::from_secs(60)), 0),
        "el borde de la ventana cuenta como dentro"
    );
}

#[test]
fn ventana_cero_desactiva_el_reintento() {
    assert!(!politica(0).debe_reintentar(ERROR_REAL, Some(Duration::from_millis(1)), 0));
    let (llamadas, resultado, _) = ejecutar(
        politica(0),
        Some(Duration::from_millis(1)),
        &[FalloConexion::Arti(ERROR_REAL)],
    );
    assert_eq!((llamadas, resultado.is_err()), (1, true));
}

#[test]
fn un_fallo_de_circuito_tras_arrancar_se_reintenta_y_sale_bien() {
    let (llamadas, resultado, pausas) = ejecutar(
        politica(60),
        Some(Duration::from_secs(1)),
        &[FalloConexion::Arti(ERROR_REAL)],
    );
    assert_eq!(llamadas, 2);
    assert_eq!(resultado, Ok(7));
    assert_eq!(
        pausas,
        vec![Duration::from_secs(10)],
        "una sola pausa, la configurada"
    );
}

#[test]
fn como_mucho_un_reintento() {
    let (llamadas, resultado, pausas) = ejecutar(
        politica(60),
        Some(Duration::from_secs(1)),
        &[
            FalloConexion::Arti(ERROR_REAL),
            FalloConexion::Arti(ERROR_REAL),
            FalloConexion::Arti(ERROR_REAL),
        ],
    );
    assert_eq!(llamadas, 2);
    assert_eq!(
        resultado,
        Err(ERROR_REAL.to_string()),
        "se devuelve el segundo error"
    );
    assert_eq!(pausas.len(), 1);
}

#[test]
fn otros_errores_no_se_reintentan() {
    let (llamadas, resultado, pausas) = ejecutar(
        politica(60),
        Some(Duration::from_secs(1)),
        &[FalloConexion::Arti(OTRO_ERROR)],
    );
    assert_eq!((llamadas, pausas.len()), (1, 0));
    assert_eq!(resultado, Err(OTRO_ERROR.to_string()));
}

#[test]
fn fuera_de_la_ventana_no_se_reintenta() {
    let (llamadas, _, _) = ejecutar(
        politica(60),
        Some(Duration::from_secs(120)),
        &[FalloConexion::Arti(ERROR_REAL)],
    );
    assert_eq!(llamadas, 1);
    let (llamadas, _, _) = ejecutar(politica(60), None, &[FalloConexion::Arti(ERROR_REAL)]);
    assert_eq!(llamadas, 1, "sin arranque correcto no hay ventana");
}

#[test]
fn el_tiempo_agotado_no_se_reintenta() {
    let (llamadas, resultado, pausas) = ejecutar(
        politica(60),
        Some(Duration::from_secs(1)),
        &[FalloConexion::TiempoAgotado],
    );
    assert_eq!((llamadas, pausas.len()), (1, 0));
    assert_eq!(resultado, Err("tiempo agotado".to_string()));
}

#[test]
fn opciones_por_defecto_y_desde_toml() {
    let red = ConfiguracionRedHttp::default();
    assert_eq!(
        (
            red.ventana_reintento_tras_arranque_ms,
            red.pausa_reintento_ms
        ),
        (60_000, 10_000)
    );
    let cfg = ConfiguracionWodw::desde_texto(
        "[red]\nventana_reintento_tras_arranque_ms = 0\npausa_reintento_ms = 2500\n",
    )
    .expect("configuración válida");
    let p = PoliticaReintento::desde_red(&cfg.red);
    assert_eq!(p.ventana, Duration::ZERO);
    assert_eq!(p.pausa, Duration::from_millis(2500));
}

#[test]
fn una_pausa_mayor_que_el_plazo_de_conexion_se_rechaza() {
    let texto = "[red]\ntiempo_espera_conexion_ms = 1000\npausa_reintento_ms = 1001\n";
    assert!(ConfiguracionWodw::desde_texto(texto).is_err());
}
