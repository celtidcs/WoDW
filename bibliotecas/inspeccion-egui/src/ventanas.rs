//! # Ventanas secundarias (viewports) de la sesión
//!
//! Una aplicación de `egui` puede abrir ventanas propias mediante `show_viewport_immediate` o
//! `show_viewport_deferred`. Este módulo mantiene el estado de las ventanas secundarias abiertas
//! en el último fotograma, traduce el selector textual del protocolo a un [`egui::ViewportId`] y
//! coordina el puente local al hilo que recoge la salida de los viewports inmediatos.

use super::sesion::{punto_a_json, DURACION_DEL_FOTOGRAMA};
use super::{accesibilidad, pintado, CodigoDeFallo, Fallo, UltimoFotograma};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

/// Nombre reservado de la ventana principal en el protocolo.
pub(crate) const NOMBRE_VENTANA_PRINCIPAL: &str = "principal";

/// Tamaño inicial de una ventana secundaria cuando su constructor no indica `inner_size`, en
/// puntos: el tamaño clásico de 640×480 que cabe en cualquier interfaz de escritorio.
pub(crate) const TAMANO_POR_DEFECTO_DE_VENTANA_SECUNDARIA: egui::Vec2 = egui::vec2(640.0, 480.0);

/// Estado acumulado de una ventana secundaria abierta.
pub(crate) struct VentanaSecundaria {
    /// Identificador de `egui` de esta ventana.
    pub(crate) id: egui::ViewportId,
    /// Identificador de la ventana padre.
    pub(crate) padre: egui::ViewportId,
    /// Clase de viewport (`Immediate` o `Deferred`).
    pub(crate) clase: egui::ViewportClass,
    /// Tamaño actual de la ventana, en puntos.
    pub(crate) tamano: egui::Vec2,
    /// Última posición conocida del puntero dentro de esta ventana.
    pub(crate) puntero: Option<egui::Pos2>,
    /// Título indicado por la aplicación en el `ViewportBuilder`.
    pub(crate) titulo_del_constructor: Option<String>,
    /// Último título pedido mediante `ViewportCommand::Title`.
    pub(crate) titulo_ordenado: Option<String>,
    /// Lo que salió del último fotograma de esta ventana.
    pub(crate) ultimo: UltimoFotograma,
}

impl VentanaSecundaria {
    /// Título efectivo de la ventana: manda la última orden `Title` sobre el constructor.
    pub(crate) fn titulo(&self) -> Option<&str> {
        self.titulo_ordenado
            .as_deref()
            .or(self.titulo_del_constructor.as_deref())
    }

    /// Descripción JSON de esta ventana secundaria, con la misma estructura de accesibilidad y
    /// textos que la ventana principal.
    fn a_json(&self) -> Value {
        let nodos = self
            .ultimo
            .arbol()
            .map(accesibilidad::aplanar)
            .unwrap_or_default();
        let foco = self.ultimo.arbol().map(|arbol| arbol.focus.0);
        let textos = pintado::textos_pintados(self.ultimo.formas());
        let clase = match self.clase {
            egui::ViewportClass::Root => "principal",
            egui::ViewportClass::Deferred => "diferida",
            egui::ViewportClass::Immediate => "inmediata",
            egui::ViewportClass::EmbeddedWindow => "incrustada",
        };
        json!({
            "id": id_a_texto(self.id),
            "padre": id_a_texto(self.padre),
            "clase": clase,
            "titulo": self.titulo(),
            "pantalla": { "ancho": self.tamano.x, "alto": self.tamano.y },
            "puntero": self.puntero.map(punto_a_json),
            "accesibilidad": accesibilidad::a_json(&nodos, foco),
            "textos": pintado::a_json(&textos),
            "emergentes": pintado::textos_dentro_de(&textos, self.ultimo.zonas_emergentes()),
        })
    }
}

/// Resultado de ejecutar un fotograma de una ventana secundaria, antes de integrarlo en la sesión.
pub(crate) struct SalidaDeVentana {
    /// Identificador de la ventana.
    pub(crate) id: egui::ViewportId,
    /// Identificador de su ventana padre.
    pub(crate) padre: egui::ViewportId,
    /// Clase de viewport.
    pub(crate) clase: egui::ViewportClass,
    /// Título propuesto por el constructor de la ventana.
    pub(crate) titulo_del_constructor: Option<String>,
    /// Tamaño con el que se ejecutó este fotograma.
    pub(crate) tamano: egui::Vec2,
    /// Salida completa de `egui` para este fotograma.
    pub(crate) salida: egui::FullOutput,
    /// Zonas de textos emergentes visibles en este fotograma.
    pub(crate) zonas_emergentes: Vec<egui::Rect>,
    /// Última posición del puntero entregada a esta ventana en este fotograma, si se movió.
    pub(crate) puntero_nuevo: Option<egui::Pos2>,
}

/// Conjunto ordenado de las ventanas secundarias vivas en la sesión.
#[derive(Default)]
pub(crate) struct Ventanas {
    /// Estado de cada ventana secundaria por su identificador de `egui`.
    por_id: HashMap<egui::ViewportId, VentanaSecundaria>,
    /// Orden determinista en que aparecieron las ventanas en el último fotograma.
    orden: Vec<egui::ViewportId>,
}

impl Ventanas {
    /// Traduce el campo opcional `ventana` de una petición al [`egui::ViewportId`] concreto.
    ///
    /// Sin campo, o con `"principal"`, devuelve [`egui::ViewportId::ROOT`]. En otro caso busca
    /// primero coincidencia exacta con el identificador hexadecimal y después con el título de la
    /// ventana.
    ///
    /// # Errores
    /// [`CodigoDeFallo::VentanaNoEncontrada`] si ninguna ventana abierta coincide.
    pub(crate) fn resolver(&self, selector: Option<&str>) -> Result<egui::ViewportId, Fallo> {
        let Some(selector) = selector else {
            return Ok(egui::ViewportId::ROOT);
        };
        if selector == NOMBRE_VENTANA_PRINCIPAL {
            return Ok(egui::ViewportId::ROOT);
        }
        if let Some(&id) = self.orden.iter().find(|&&id| id_a_texto(id) == selector) {
            return Ok(id);
        }
        if let Some(&id) = self.orden.iter().find(|&&id| {
            self.por_id
                .get(&id)
                .and_then(VentanaSecundaria::titulo)
                .is_some_and(|titulo| titulo == selector)
        }) {
            return Ok(id);
        }
        Err(Fallo::nuevo(
            CodigoDeFallo::VentanaNoEncontrada,
            format!("la ventana «{selector}» no está abierta en el último fotograma"),
        ))
    }

    /// Consulta una ventana secundaria por su identificador.
    pub(crate) fn obtener(&self, id: egui::ViewportId) -> Option<&VentanaSecundaria> {
        self.por_id.get(&id)
    }

    /// Actualiza el tamaño de una ventana secundaria existente.
    pub(crate) fn fijar_tamano(&mut self, id: egui::ViewportId, tamano: egui::Vec2) {
        if let Some(ventana) = self.por_id.get_mut(&id) {
            ventana.tamano = tamano;
        }
    }

    /// Mapa de tamaños conocidos de todas las ventanas secundarias abiertas.
    pub(crate) fn tamanos(&self) -> HashMap<egui::ViewportId, egui::Vec2> {
        self.por_id
            .iter()
            .map(|(&id, ventana)| (id, ventana.tamano))
            .collect()
    }

    /// Sustituye el conjunto de ventanas abiertas por las que se ejecutaron en el último fotograma,
    /// conservando el estado persistente (puntero, título ordenado y tamaño) de las que siguen
    /// vivas.
    pub(crate) fn integrar(&mut self, salidas: Vec<SalidaDeVentana>) {
        let mut anteriores = std::mem::take(&mut self.por_id);
        let mut nuevo_orden = Vec::with_capacity(salidas.len());
        let mut nuevas = HashMap::with_capacity(salidas.len());

        for mut resultado in salidas {
            let previa = anteriores.remove(&resultado.id);
            let mut titulo_ordenado = previa.as_ref().and_then(|v| v.titulo_ordenado.clone());
            let mut tamano = resultado.tamano;

            for orden in resultado
                .salida
                .viewport_output
                .get(&resultado.id)
                .into_iter()
                .flat_map(|vista| vista.commands.iter())
            {
                match orden {
                    egui::ViewportCommand::Title(titulo) => {
                        titulo_ordenado = Some(titulo.clone());
                    }
                    egui::ViewportCommand::InnerSize(nuevo) => {
                        tamano = *nuevo;
                    }
                    _ => {}
                }
            }

            let puntero = resultado
                .puntero_nuevo
                .or_else(|| previa.as_ref().and_then(|v| v.puntero));
            let ultimo = UltimoFotograma::nuevo(
                std::mem::take(&mut resultado.salida.shapes),
                resultado.salida.platform_output.accesskit_update.take(),
                resultado.salida.pixels_per_point,
                resultado.zonas_emergentes,
            );
            let ventana = VentanaSecundaria {
                id: resultado.id,
                padre: resultado.padre,
                clase: resultado.clase,
                tamano,
                puntero,
                titulo_del_constructor: resultado.titulo_del_constructor,
                titulo_ordenado,
                ultimo,
            };
            nuevo_orden.push(resultado.id);
            nuevas.insert(resultado.id, ventana);
        }

        self.por_id = nuevas;
        self.orden = nuevo_orden;
    }

    /// Lista JSON de todas las ventanas secundarias abiertas, en orden determinista.
    pub(crate) fn a_json(&self) -> Value {
        let lista: Vec<Value> = self
            .orden
            .iter()
            .filter_map(|id| self.por_id.get(id))
            .map(VentanaSecundaria::a_json)
            .collect();
        Value::Array(lista)
    }
}

/// Representación textual estable de un identificador de ventana para el protocolo JSON.
pub(crate) fn id_a_texto(id: egui::ViewportId) -> String {
    if id == egui::ViewportId::ROOT {
        NOMBRE_VENTANA_PRINCIPAL.to_string()
    } else {
        format!("{:016x}", id.0.value())
    }
}

/// Construye un [`egui::RawInput`] para una ventana concreta en el instante `tiempo`.
pub(crate) fn construir_entrada(
    id: egui::ViewportId,
    padre: Option<egui::ViewportId>,
    titulo: Option<String>,
    tamano: egui::Vec2,
    tiempo: f64,
    eventos: Vec<egui::Event>,
    eventos_de_ventana: Vec<egui::ViewportEvent>,
) -> egui::RawInput {
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, tamano);
    let mut viewports = egui::ViewportIdMap::default();
    viewports.insert(
        id,
        egui::ViewportInfo {
            parent: padre,
            title: titulo,
            events: eventos_de_ventana,
            inner_rect: Some(rect),
            focused: Some(true),
            ..Default::default()
        },
    );
    egui::RawInput {
        viewport_id: id,
        viewports,
        screen_rect: Some(rect),
        time: Some(tiempo),
        predicted_dt: DURACION_DEL_FOTOGRAMA,
        events: eventos,
        ..Default::default()
    }
}

/// Rectángulos de las capas de textos emergentes visibles en el contexto actual.
pub(crate) fn zonas_emergentes_de(ctx: &egui::Context) -> Vec<egui::Rect> {
    ctx.memory(|memoria| {
        memoria
            .areas()
            .visible_layer_ids()
            .into_iter()
            .filter(|capa| capa.order == egui::Order::Tooltip)
            .filter_map(|capa| memoria.area_rect(capa.id))
            .collect()
    })
}

/// Tamaño con que arranca o continúa una ventana secundaria en este fotograma.
pub(crate) fn tamano_para_ventana(
    id: egui::ViewportId,
    builder: &egui::ViewportBuilder,
    conocidos: &HashMap<egui::ViewportId, egui::Vec2>,
) -> egui::Vec2 {
    conocidos
        .get(&id)
        .copied()
        .or(builder.inner_size)
        .unwrap_or(TAMANO_POR_DEFECTO_DE_VENTANA_SECUNDARIA)
}

/// Estado temporal local al hilo mientras se ejecuta `Context::run_ui` del fotograma principal,
/// para atender los viewports inmediatos que la aplicación invoque durante ese pase.
struct PuenteInmediato {
    tiempo: f64,
    objetivo: egui::ViewportId,
    eventos: Vec<egui::Event>,
    eventos_de_ventana: Vec<egui::ViewportEvent>,
    tamanos_conocidos: HashMap<egui::ViewportId, egui::Vec2>,
    salidas: Vec<SalidaDeVentana>,
}

thread_local! {
    static PUENTE_INMEDIATO: RefCell<Option<PuenteInmediato>> = const { RefCell::new(None) };
    static RENDERER_INSTALADO: Cell<bool> = const { Cell::new(false) };
}

/// Guardia RAII que activa el puente de viewports inmediatos durante un fotograma y lo retira al
/// salir del ámbito.
pub(crate) struct GuardiaInmediato;

impl GuardiaInmediato {
    /// Instala el puente en el hilo actual y garantiza que el renderer inmediato de `egui` esté
    /// registrado en este hilo.
    pub(crate) fn instalar(
        tiempo: f64,
        objetivo: egui::ViewportId,
        eventos: Vec<egui::Event>,
        eventos_de_ventana: Vec<egui::ViewportEvent>,
        tamanos_conocidos: HashMap<egui::ViewportId, egui::Vec2>,
    ) -> Self {
        RENDERER_INSTALADO.with(|instalado| {
            if !instalado.get() {
                egui::Context::set_immediate_viewport_renderer(atender_viewport_inmediato);
                instalado.set(true);
            }
        });
        PUENTE_INMEDIATO.with(|celda| {
            *celda.borrow_mut() = Some(PuenteInmediato {
                tiempo,
                objetivo,
                eventos,
                eventos_de_ventana,
                tamanos_conocidos,
                salidas: Vec::new(),
            });
        });
        Self
    }

    /// Retira el puente y devuelve las salidas recogidas de todos los viewports inmediatos.
    pub(crate) fn recoger(self) -> Vec<SalidaDeVentana> {
        PUENTE_INMEDIATO.with(|celda| {
            celda
                .borrow_mut()
                .take()
                .map(|puente| puente.salidas)
                .unwrap_or_default()
        })
    }
}

impl Drop for GuardiaInmediato {
    fn drop(&mut self) {
        PUENTE_INMEDIATO.with(|celda| {
            let _ = celda.borrow_mut().take();
        });
    }
}

/// Callback registrado con `egui::Context::set_immediate_viewport_renderer` para ejecutar los
/// viewports inmediatos sin ventana real.
fn atender_viewport_inmediato(ctx: &egui::Context, mut viewport: egui::ImmediateViewport<'_>) {
    let parametros = PUENTE_INMEDIATO.with(|celda| {
        let mut prestamo = celda.borrow_mut();
        let puente = prestamo.as_mut()?;
        let tamano = tamano_para_ventana(
            viewport.ids.this,
            &viewport.builder,
            &puente.tamanos_conocidos,
        );
        let (eventos, eventos_de_ventana) = if puente.objetivo == viewport.ids.this {
            (
                std::mem::take(&mut puente.eventos),
                std::mem::take(&mut puente.eventos_de_ventana),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        Some((puente.tiempo, tamano, eventos, eventos_de_ventana))
    });

    let Some((tiempo, tamano, eventos, eventos_de_ventana)) = parametros else {
        return;
    };

    let puntero_nuevo = ultimo_puntero(&eventos);
    let entrada = construir_entrada(
        viewport.ids.this,
        Some(viewport.ids.parent),
        viewport.builder.title.clone(),
        tamano,
        tiempo,
        eventos,
        eventos_de_ventana,
    );
    let salida = ctx.run_ui(entrada, |ui| (viewport.viewport_ui_cb)(ui));
    let zonas_emergentes = zonas_emergentes_de(ctx);

    PUENTE_INMEDIATO.with(|celda| {
        if let Some(puente) = celda.borrow_mut().as_mut() {
            puente.salidas.push(SalidaDeVentana {
                id: viewport.ids.this,
                padre: viewport.ids.parent,
                clase: egui::ViewportClass::Immediate,
                titulo_del_constructor: viewport.builder.title.clone(),
                tamano,
                salida,
                zonas_emergentes,
                puntero_nuevo,
            });
        }
    });
}

/// Última posición de `PointerMoved` presente en la lista de eventos de un fotograma.
pub(crate) fn ultimo_puntero(eventos: &[egui::Event]) -> Option<egui::Pos2> {
    eventos.iter().rev().find_map(|evento| match evento {
        egui::Event::PointerMoved(posicion) => Some(*posicion),
        _ => None,
    })
}
