//! Barrera: para una navegación, WoDW envía exactamente las
//! mismas cabeceras, en el mismo orden y con los mismos valores que Tor
//! Browser. La referencia es una petición real de Tor Browser 16.0
//! (descarga oficial con la firma comprobada), capturada contra un servidor
//! local: ver `tests/datos/LEEME.md`.

use wodw::configuracion::ConfiguracionRedHttp;
use wodw::maestro::red::PeticionHttp;

/// Bytes exactos que envió Tor Browser 16.0 al abrir `http://127.0.0.1:18083/`.
const TOR_BROWSER: &[u8] = include_bytes!("datos/tor-browser-16.0-navegacion.bin");

#[test]
fn la_navegacion_es_identica_a_la_de_tor_browser() {
    let peticion = PeticionHttp::get("127.0.0.1", 18083, "/").expect("petición");
    let wodw = peticion.serializar(&ConfiguracionRedHttp::default());
    assert_eq!(
        String::from_utf8_lossy(&wodw),
        String::from_utf8_lossy(TOR_BROWSER),
        "las cabeceras de WoDW difieren de las de Tor Browser"
    );
}

#[test]
fn en_un_servicio_onion_solo_cambia_el_host() {
    let onion = "juhanurmihxlp77nkq76byazcldy2hlmovfu2epvl5ankdibsot4csyd.onion";
    let peticion = PeticionHttp::get(onion, 80, "/").expect("petición");
    let wodw =
        String::from_utf8(peticion.serializar(&ConfiguracionRedHttp::default())).expect("texto");
    let referencia = String::from_utf8_lossy(TOR_BROWSER)
        .replace("Host: 127.0.0.1:18083", &format!("Host: {onion}"));
    assert_eq!(wodw, referencia);
}
