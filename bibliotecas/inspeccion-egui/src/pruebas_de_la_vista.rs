//! Pruebas de los destinos que un panel con desplazamiento deja fuera de la vista, y de la
//! respuesta con que termina la sesión.

use crate::{AplicacionInspeccionable, Fallo, Sesion, UltimoFotograma};
use serde_json::{json, Value};

/// Pantalla de las sesiones de prueba, en puntos.
const PANTALLA: egui::Vec2 = egui::vec2(800.0, 600.0);

/// Alto de la lista con desplazamiento: deja ver solo sus primeros botones.
const ALTO_DE_LA_LISTA: f32 = 100.0;

/// Botones de la lista. Con este número, el último queda muy por debajo del borde de la lista.
const BOTONES_DE_LA_LISTA: usize = 20;

/// Rótulo del botón que ocupa lo que queda de pantalla bajo la lista: allí caería el centro sin
/// recortar de los botones que la lista no deja ver.
const VECINO: &str = "Vecino de debajo";

/// Rótulo de un botón colocado por debajo del borde de la pantalla, fuera de toda lista.
const FUERA_DE_LA_PANTALLA: &str = "Fuera de la pantalla";

/// Dónde está ese botón: por debajo de los 600 puntos de alto de la pantalla.
const RECT_FUERA_DE_LA_PANTALLA: egui::Rect =
    egui::Rect::from_min_max(egui::pos2(20.0, 700.0), egui::pos2(220.0, 730.0));

/// Lo más que puede ocupar la respuesta a «salir»: tiene que caber entera en la tubería de
/// salida aunque nadie la lea, y la más pequeña habitual, la de Windows, es de 4096 bytes.
const TOPE_DE_LA_RESPUESTA_A_SALIR: usize = 512;

/// El rótulo del botón `numero` de la lista.
fn rotulo(numero: usize) -> String {
    format!("Elemento {numero} de la lista")
}

/// Aplicación con una lista corta de botones dentro de un panel con desplazamiento, un botón
/// debajo y otro fuera de la pantalla. Anota los rótulos de los botones pulsados.
#[derive(Default)]
struct AppConLista {
    pulsados: Vec<String>,
}

impl AplicacionInspeccionable for AppConLista {
    fn fotograma(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(ALTO_DE_LA_LISTA)
                .show(ui, |ui| {
                    for numero in 0..BOTONES_DE_LA_LISTA {
                        let rotulo = rotulo(numero);
                        if ui.add(egui::Button::new(&rotulo)).clicked() {
                            self.pulsados.push(rotulo);
                        }
                    }
                });
            let resto = ui.available_rect_before_wrap();
            if ui.put(resto, egui::Button::new(VECINO)).clicked() {
                self.pulsados.push(VECINO.to_string());
            }
            let fuera = egui::Button::new(FUERA_DE_LA_PANTALLA);
            if ui.put(RECT_FUERA_DE_LA_PANTALLA, fuera).clicked() {
                self.pulsados.push(FUERA_DE_LA_PANTALLA.to_string());
            }
        });
    }

    fn estado_propio(&self, _ultimo: &UltimoFotograma) -> Value {
        json!({ "pulsados": self.pulsados })
    }

    fn accion_propia(&mut self, _nombre: &str, _datos: &Value) -> Option<Result<Value, Fallo>> {
        None
    }

    fn trabajos_pendientes(&self) -> bool {
        false
    }
}

/// Una sesión sobre la aplicación con lista, sin carpeta.
fn sesion_con_lista() -> Sesion<AppConLista> {
    Sesion::nueva(
        egui::Context::default(),
        AppConLista::default(),
        PANTALLA,
        None,
    )
}

/// Un clic por etiqueta sobre un botón que la lista deja por debajo de su borde lo desplaza a
/// la vista y lo pulsa a él, nunca al botón que hay en ese punto de la pantalla.
#[test]
fn un_clic_sobre_un_control_fuera_de_la_vista_lo_desplaza_y_lo_pulsa() {
    let mut sesion = sesion_con_lista();
    let ultimo = rotulo(BOTONES_DE_LA_LISTA - 1);
    let peticion = json!({"accion": "clic", "etiqueta_contiene": ultimo});
    let respuesta = sesion.atender(&peticion.to_string());
    assert_eq!(respuesta["ok"], true, "el clic falló: {respuesta}");
    assert_eq!(
        respuesta["estado"]["aplicacion"]["pulsados"],
        json!([ultimo]),
        "el clic no pulsó el botón pedido"
    );
}

/// Un control que no se puede llevar a la vista no se pulsa: la respuesta es un fallo con su
/// código y no se pulsa nada en su lugar.
#[test]
fn un_control_que_no_se_puede_ver_no_se_pulsa() {
    let mut sesion = sesion_con_lista();
    let peticion = json!({"accion": "clic", "etiqueta": FUERA_DE_LA_PANTALLA});
    let respuesta = sesion.atender(&peticion.to_string());
    assert_eq!(
        respuesta["ok"], false,
        "un control fuera de la vista se dio por pulsado"
    );
    assert_eq!(
        respuesta["error"]["codigo"], "elemento_fuera_de_la_vista",
        "código inesperado: {respuesta}"
    );
    assert_eq!(
        respuesta["estado"]["aplicacion"]["pulsados"],
        json!([]),
        "se pulsó otro control en su lugar"
    );
}

/// La respuesta a «salir» es corta y no lleva el estado: así cabe en la tubería aunque quien
/// maneja la sesión no la lea, y el proceso puede terminar.
#[test]
fn la_respuesta_a_salir_es_corta_y_no_lleva_el_estado() {
    let mut sesion = sesion_con_lista();
    let respuesta = sesion.atender(r#"{"accion":"salir"}"#);
    assert_eq!(respuesta["ok"], true, "salir falló: {respuesta}");
    assert!(
        respuesta.get("estado").is_none(),
        "la respuesta a salir lleva el estado"
    );
    let bytes = respuesta.to_string().len();
    assert!(
        bytes <= TOPE_DE_LA_RESPUESTA_A_SALIR,
        "la respuesta a salir ocupa {bytes} bytes"
    );
    assert!(sesion.terminada(), "la sesión no terminó");
}
