//! Pruebas de varias ventanas (viewports inmediatos y diferidos de `egui`).

use crate::{AplicacionInspeccionable, Fallo, Sesion, UltimoFotograma};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

/// Tamaño de la ventana principal en estas pruebas, en puntos.
const PANTALLA_PRINCIPAL: egui::Vec2 = egui::vec2(800.0, 600.0);

/// Tamaño inicial de la ventana secundaria inmediata, en puntos.
const TAMANO_SECUNDARIA: [f32; 2] = [360.0, 240.0];

/// Título de la ventana secundaria inmediata.
const TITULO_INMEDIATA: &str = "Ajustes";

/// Título de la ventana secundaria diferida.
const TITULO_DIFERIDA: &str = "Inspector";

/// Rótulo del botón de la ventana principal que abre la ventana inmediata.
const BOTON_ABRIR: &str = "Abrir ajustes";

/// Rótulo del botón dentro de la ventana inmediata.
const BOTON_EN_INMEDIATA: &str = "Aplicar cambios";

/// Rótulo del botón dentro de la ventana diferida.
const BOTON_EN_DIFERIDA: &str = "Actualizar";

/// Aplicación de prueba capaz de abrir una ventana inmediata y otra diferida.
struct AppConVentanas {
    inmediata_abierta: bool,
    pulsaciones_inmediata: u32,
    diferida_abierta: Arc<AtomicBool>,
    pulsaciones_diferida: Arc<AtomicU32>,
}

impl Default for AppConVentanas {
    fn default() -> Self {
        Self {
            inmediata_abierta: false,
            pulsaciones_inmediata: 0,
            diferida_abierta: Arc::new(AtomicBool::new(false)),
            pulsaciones_diferida: Arc::new(AtomicU32::new(0)),
        }
    }
}

impl AplicacionInspeccionable for AppConVentanas {
    fn fotograma(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            if ui.add(egui::Button::new(BOTON_ABRIR)).clicked() {
                self.inmediata_abierta = true;
            }
        });

        if self.inmediata_abierta {
            let mut cerrar = false;
            ui.ctx().show_viewport_immediate(
                egui::ViewportId::from_hash_of("ventana_ajustes"),
                egui::ViewportBuilder::default()
                    .with_title(TITULO_INMEDIATA)
                    .with_inner_size(TAMANO_SECUNDARIA),
                |ui, _clase| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        if ui.add(egui::Button::new(BOTON_EN_INMEDIATA)).clicked() {
                            self.pulsaciones_inmediata += 1;
                        }
                    });
                    if ui.ctx().input(|i| i.viewport().close_requested()) {
                        cerrar = true;
                    }
                },
            );
            if cerrar {
                self.inmediata_abierta = false;
            }
        }

        if self.diferida_abierta.load(Ordering::Relaxed) {
            let abierta = Arc::clone(&self.diferida_abierta);
            let pulsaciones = Arc::clone(&self.pulsaciones_diferida);
            ui.ctx().show_viewport_deferred(
                egui::ViewportId::from_hash_of("ventana_inspector"),
                egui::ViewportBuilder::default()
                    .with_title(TITULO_DIFERIDA)
                    .with_inner_size([320.0, 200.0]),
                move |ui, _clase| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        if ui.add(egui::Button::new(BOTON_EN_DIFERIDA)).clicked() {
                            pulsaciones.fetch_add(1, Ordering::Relaxed);
                        }
                    });
                    if ui.ctx().input(|i| i.viewport().close_requested()) {
                        abierta.store(false, Ordering::Relaxed);
                    }
                },
            );
        }
    }

    fn estado_propio(&self, _ultimo: &UltimoFotograma) -> Value {
        json!({
            "inmediata_abierta": self.inmediata_abierta,
            "pulsaciones_inmediata": self.pulsaciones_inmediata,
            "diferida_abierta": self.diferida_abierta.load(Ordering::Relaxed),
            "pulsaciones_diferida": self.pulsaciones_diferida.load(Ordering::Relaxed),
        })
    }

    fn accion_propia(&mut self, nombre: &str, _datos: &Value) -> Option<Result<Value, Fallo>> {
        match nombre {
            "abrir_diferida" => {
                self.diferida_abierta.store(true, Ordering::Relaxed);
                Some(Ok(json!({ "abierta": true })))
            }
            _ => None,
        }
    }

    fn trabajos_pendientes(&self) -> bool {
        false
    }
}

/// Atiende una petición y exige que salga bien.
fn pedir(sesion: &mut Sesion<AppConVentanas>, peticion: Value) -> Value {
    let respuesta = sesion.atender(&peticion.to_string());
    assert_eq!(respuesta["ok"], true, "falló {peticion}: {respuesta}");
    respuesta
}

/// Una sesión nueva sin ventanas secundarias muestra una lista vacía de ventanas.
#[test]
fn sin_ventanas_secundarias_la_lista_esta_vacia() {
    let mut sesion = Sesion::nueva(
        egui::Context::default(),
        AppConVentanas::default(),
        PANTALLA_PRINCIPAL,
        None,
    );
    let respuesta = pedir(&mut sesion, json!({"accion": "estado"}));
    assert_eq!(respuesta["estado"]["ventanas"], json!([]));
}

/// Una ventana inmediata aparece en el estado, recibe clics por título o id, se redimensiona,
/// se captura y responde al cierre.
#[test]
fn ventana_inmediata_se_inspecciona_pulsa_captura_y_cierra() {
    let mut sesion = Sesion::nueva(
        egui::Context::default(),
        AppConVentanas::default(),
        PANTALLA_PRINCIPAL,
        None,
    );

    // Abre la ventana secundaria pulsando el botón de la principal.
    let tras_abrir = pedir(
        &mut sesion,
        json!({"accion": "clic", "etiqueta": BOTON_ABRIR}),
    );
    let ventanas = tras_abrir["estado"]["ventanas"]
        .as_array()
        .expect("ventanas");
    assert_eq!(
        ventanas.len(),
        1,
        "se esperaba una ventana secundaria: {ventanas:?}"
    );

    let secundaria = &ventanas[0];
    let id_secundaria = secundaria["id"].as_str().expect("id").to_string();
    assert_eq!(secundaria["padre"], "principal");
    assert_eq!(secundaria["clase"], "inmediata");
    assert_eq!(secundaria["titulo"], TITULO_INMEDIATA);
    assert_eq!(secundaria["pantalla"]["ancho"], TAMANO_SECUNDARIA[0]);
    assert_eq!(secundaria["pantalla"]["alto"], TAMANO_SECUNDARIA[1]);

    // El botón de la ventana secundaria aparece en su propio árbol de accesibilidad.
    let nodos = secundaria["accesibilidad"]["nodos"]
        .as_array()
        .expect("nodos");
    assert!(
        nodos.iter().any(|n| n["etiqueta"] == BOTON_EN_INMEDIATA),
        "falta el botón en la ventana secundaria: {nodos:?}"
    );

    // Clic por título de ventana.
    pedir(
        &mut sesion,
        json!({"accion": "clic", "ventana": TITULO_INMEDIATA, "etiqueta": BOTON_EN_INMEDIATA}),
    );
    assert_eq!(sesion.app().pulsaciones_inmediata, 1);

    // Clic por identificador hexadecimal de ventana.
    pedir(
        &mut sesion,
        json!({"accion": "clic", "ventana": id_secundaria, "etiqueta": BOTON_EN_INMEDIATA}),
    );
    assert_eq!(sesion.app().pulsaciones_inmediata, 2);

    // Redimensionar y capturar la ventana secundaria.
    pedir(
        &mut sesion,
        json!({"accion": "tamano_pantalla", "ventana": TITULO_INMEDIATA, "ancho": 420, "alto": 300}),
    );
    let captura = pedir(
        &mut sesion,
        json!({"accion": "captura", "ventana": TITULO_INMEDIATA}),
    );
    assert_eq!(captura["resultado"]["ancho"], 420);
    assert_eq!(captura["resultado"]["alto"], 300);

    // Cerrar la ventana secundaria la retira del estado.
    let tras_cerrar = pedir(
        &mut sesion,
        json!({"accion": "cerrar_ventana", "ventana": TITULO_INMEDIATA}),
    );
    assert_eq!(tras_cerrar["estado"]["ventanas"], json!([]));
    assert!(!sesion.app().inmediata_abierta);
}

/// Una ventana diferida aparece en el estado y atiende peticiones dirigidas a ella.
#[test]
fn ventana_diferida_se_inspecciona_y_recibe_clics() {
    let mut sesion = Sesion::nueva(
        egui::Context::default(),
        AppConVentanas::default(),
        PANTALLA_PRINCIPAL,
        None,
    );
    let tras_abrir = pedir(&mut sesion, json!({"accion": "abrir_diferida"}));
    let ventanas = tras_abrir["estado"]["ventanas"]
        .as_array()
        .expect("ventanas");
    assert_eq!(ventanas.len(), 1, "{ventanas:?}");
    assert_eq!(ventanas[0]["clase"], "diferida");
    assert_eq!(ventanas[0]["titulo"], TITULO_DIFERIDA);

    pedir(
        &mut sesion,
        json!({"accion": "clic", "ventana": TITULO_DIFERIDA, "etiqueta": BOTON_EN_DIFERIDA}),
    );
    assert_eq!(sesion.app().pulsaciones_diferida.load(Ordering::Relaxed), 1);

    let tras_cerrar = pedir(
        &mut sesion,
        json!({"accion": "cerrar_ventana", "ventana": TITULO_DIFERIDA}),
    );
    assert_eq!(tras_cerrar["estado"]["ventanas"], json!([]));
}

/// Pedir una ventana inexistente devuelve el código estable `ventana_no_encontrada`.
#[test]
fn ventana_inexistente_da_ventana_no_encontrada() {
    let mut sesion = Sesion::nueva(
        egui::Context::default(),
        AppConVentanas::default(),
        PANTALLA_PRINCIPAL,
        None,
    );
    let respuesta = sesion.atender(
        &json!({"accion": "clic", "ventana": "NoExiste", "etiqueta": BOTON_ABRIR}).to_string(),
    );
    assert_eq!(respuesta["ok"], false);
    assert_eq!(respuesta["error"]["codigo"], "ventana_no_encontrada");
}
