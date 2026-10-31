//! Una dirección onion que imita a una verificada (mismo principio o
//! mismo final) no se abre sin avisar.

use wodw::configuracion::{ConfiguracionSeguridad, ConfiguracionWodw, Fiabilidad};
use wodw::seguridad::gemelas::{buscar_gemela, DireccionVerificada};
use wodw::ui::{EstadoContenido, VentanaPrincipal};

/// Etiqueta v3 de Ahmia, verificada en la configuración por defecto.
const VERIFICADA: &str = "juhanurmihxlp77nkq76byazcldy2hlmovfu2epvl5ankdibsot4csyd";
/// Longitud de una etiqueta onion v3.
const LONGITUD_V3: usize = 56;

/// Etiqueta v3 con `principio` delante, `final_` justo antes de la `d` de la
/// versión y relleno que no coincide con los extremos de [`VERIFICADA`].
fn etiqueta(principio: &str, final_: &str) -> String {
    let relleno = LONGITUD_V3 - principio.len() - final_.len() - 1;
    format!("{principio}{}{final_}d", "q".repeat(relleno))
}

fn url(etiqueta: &str) -> String {
    format!("http://{etiqueta}.onion/")
}

fn verificadas() -> Vec<DireccionVerificada> {
    vec![DireccionVerificada::desde_url(&url(VERIFICADA)).expect("onion")]
}

fn es_gemela(direccion: &str) -> bool {
    buscar_gemela(
        direccion,
        &verificadas(),
        &ConfiguracionSeguridad::default(),
    )
    .is_some()
}

#[test]
fn el_mismo_principio_o_el_mismo_final_es_gemela() {
    assert!(es_gemela(&url(&etiqueta("juha", ""))));
    assert!(es_gemela(&url(&etiqueta("", "4csy"))));
    assert!(es_gemela(&url(&etiqueta("juha", "4csy")).to_uppercase()));
    assert!(es_gemela(&format!(
        "https://www.{}.onion/buscar?q=1",
        etiqueta("juha", "")
    )));
}

#[test]
fn la_verificada_y_lo_que_no_se_parece_no_son_gemelas() {
    assert!(!es_gemela(&url(VERIFICADA)));
    assert!(!es_gemela(&format!("http://www.{VERIFICADA}.onion/a")));
    assert!(!es_gemela(&url(&VERIFICADA.to_uppercase())));
    // Tres caracteres por cada lado: por debajo del umbral.
    assert!(!es_gemela(&url(&etiqueta("juh", "csy"))));
    // La «d» final la comparten todas las v3: no cuenta.
    assert!(!es_gemela(&url(&etiqueta("", ""))));
    assert!(!es_gemela("http://juhanurmi.example/"));
    assert!(!es_gemela("no es una url"));
}

#[test]
fn el_umbral_viene_de_la_configuracion() {
    let estricto = ConfiguracionSeguridad {
        gemela_caracteres_principio: 3,
        gemela_caracteres_final: 3,
        ..ConfiguracionSeguridad::default()
    };
    let lista = verificadas();
    let gemela = buscar_gemela(&url(&etiqueta("juh", "")), &lista, &estricto);
    assert_eq!(
        gemela.map(DireccionVerificada::url_inicio),
        Some(url(VERIFICADA).as_str())
    );
    assert!(buscar_gemela(&url(&etiqueta("ju", "sy")), &lista, &estricto).is_none());
}

fn ventana() -> VentanaPrincipal {
    let cfg = ConfiguracionWodw::default();
    assert!(
        cfg.motores
            .lista
            .iter()
            .any(|m| m.fiabilidad == Fiabilidad::Verificado && m.plantilla.contains(VERIFICADA)),
        "calibración: Ahmia debe estar verificada por defecto"
    );
    VentanaPrincipal::nueva(cfg, None, Box::new(|| {}))
}

#[test]
fn navegar_a_una_gemela_no_la_carga() {
    let mut v = ventana();
    let gemela = url(&etiqueta("juha", ""));
    v.ir_a(&gemela);
    let contenido = v.estado().pestana_activa().contenido();
    assert_ne!(*contenido, EstadoContenido::Cargando, "la gemela se cargó");
    assert_eq!(
        *contenido,
        EstadoContenido::AvisoGemela {
            pedida: gemela.clone(),
            verificada: url(VERIFICADA),
        }
    );
    // Solo un botón explícito la abre.
    v.abrir_gemela_igualmente();
    assert_eq!(
        *v.estado().pestana_activa().contenido(),
        EstadoContenido::Cargando
    );
    assert_eq!(v.estado().pestana_activa().url(), gemela);
}

#[test]
fn sin_aviso_abrir_igualmente_no_hace_nada() {
    let mut v = ventana();
    v.abrir_gemela_igualmente();
    assert_eq!(
        *v.estado().pestana_activa().contenido(),
        EstadoContenido::Bienvenida
    );
}

#[test]
fn un_umbral_cero_se_rechaza_al_cargar() {
    for campo in ["gemela_caracteres_principio", "gemela_caracteres_final"] {
        let texto = format!(
            "[seguridad]
{campo} = 0
"
        );
        let error = ConfiguracionWodw::desde_texto(&texto).expect_err("umbral 0");
        assert!(error.to_string().contains(campo), "{error}");
    }
    // Calibración: el mismo texto con 1 se acepta.
    ConfiguracionWodw::desde_texto(
        "[seguridad]
gemela_caracteres_final = 1
",
    )
    .expect("umbral 1");
}

#[test]
fn navegar_a_la_verificada_si_la_carga() {
    let mut v = ventana();
    v.ir_a(&url(VERIFICADA));
    assert_eq!(
        *v.estado().pestana_activa().contenido(),
        EstadoContenido::Cargando
    );
}
