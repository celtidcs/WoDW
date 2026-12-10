//! # Árbol de accesibilidad del último fotograma
//!
//! `egui` describe cada control con un nodo de AccessKit: su papel (botón, casilla, campo de
//! texto…), su etiqueta, su valor, su rectángulo y si está desactivado o marcado. Es lo mismo que
//! leería un lector de pantalla, y por eso es la mejor forma de que un agente sepa qué hay en
//! pantalla y dónde pulsar. Aquí se aplana ese árbol en una lista ordenada de arriba abajo, con el
//! padre de cada nodo, y se busca en ella. Es lógica pura sobre la salida de `egui`.

use egui::accesskit;
use std::collections::{HashMap, HashSet};

/// Un control del árbol de accesibilidad, ya aplanado.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NodoAccesible {
    /// Identificador del nodo, estable mientras el control conserve su `egui::Id`.
    pub(crate) id: u64,
    /// Identificador del nodo padre; `None` en la raíz.
    pub(crate) padre: Option<u64>,
    /// El papel del control, con el nombre de `accesskit::Role` (`Button`, `CheckBox`…).
    pub(crate) rol: String,
    /// El texto que lo nombra.
    pub(crate) etiqueta: Option<String>,
    /// Su valor, en los controles que lo tienen (campos de texto, deslizadores).
    pub(crate) valor: Option<String>,
    /// Dónde está, en puntos de la interfaz.
    pub(crate) rect: Option<egui::Rect>,
    /// Si no admite interacción.
    pub(crate) desactivado: bool,
    /// Estado de una casilla: `verdadero`, `falso` o `mixto`.
    pub(crate) marcado: Option<&'static str>,
    /// Si está desplegado, en los controles que se despliegan.
    pub(crate) expandido: Option<bool>,
    /// Si está elegido, en los controles seleccionables.
    pub(crate) seleccionado: Option<bool>,
}

/// Aplana el árbol recorriéndolo en profundidad desde la raíz, en el orden de sus hijos.
///
/// Los nodos que no cuelgan de la raíz (no debería haberlos) se añaden al final, para no perder
/// ninguno. Un ciclo, que AccessKit no admite, se corta con la marca de visitados.
pub(crate) fn aplanar(arbol: &accesskit::TreeUpdate) -> Vec<NodoAccesible> {
    let por_id: HashMap<accesskit::NodeId, &accesskit::Node> =
        arbol.nodes.iter().map(|(id, nodo)| (*id, nodo)).collect();
    let hijos: HashSet<accesskit::NodeId> = arbol
        .nodes
        .iter()
        .flat_map(|(_, nodo)| nodo.children().iter().copied())
        .collect();
    let mut raices: Vec<accesskit::NodeId> = match &arbol.tree {
        Some(info) => vec![info.root],
        None => Vec::new(),
    };
    raices.extend(
        arbol
            .nodes
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| !hijos.contains(id)),
    );

    let mut visitados = HashSet::new();
    let mut aplanados = Vec::new();
    for raiz in raices {
        let mut pendientes = vec![(raiz, None)];
        while let Some((id, padre)) = pendientes.pop() {
            if !visitados.insert(id) {
                continue;
            }
            let Some(nodo) = por_id.get(&id) else {
                continue;
            };
            aplanados.push(convertir(id, padre, nodo));
            // Al revés, para que la pila los saque en su orden.
            for hijo in nodo.children().iter().rev() {
                pendientes.push((*hijo, Some(id.0)));
            }
        }
    }
    aplanados
}

/// Convierte un nodo de AccessKit al formato de la inspección.
fn convertir(id: accesskit::NodeId, padre: Option<u64>, nodo: &accesskit::Node) -> NodoAccesible {
    NodoAccesible {
        id: id.0,
        padre,
        rol: format!("{:?}", nodo.role()),
        // Con la ruta completa: así no se confunde con una llamada que pinta un rótulo.
        etiqueta: accesskit::Node::label(nodo).map(str::to_string),
        valor: nodo.value().map(str::to_string),
        rect: nodo.bounds().map(|caja| {
            egui::Rect::from_min_max(
                egui::pos2(caja.x0 as f32, caja.y0 as f32),
                egui::pos2(caja.x1 as f32, caja.y1 as f32),
            )
        }),
        desactivado: nodo.is_disabled(),
        marcado: nodo.toggled().map(|estado| match estado {
            accesskit::Toggled::True => "verdadero",
            accesskit::Toggled::False => "falso",
            accesskit::Toggled::Mixed => "mixto",
        }),
        expandido: nodo.is_expanded(),
        seleccionado: nodo.is_selected(),
    }
}

/// El nodo con ese identificador.
pub(crate) fn por_id(nodos: &[NodoAccesible], id: u64) -> Option<&NodoAccesible> {
    nodos.iter().find(|nodo| nodo.id == id)
}

/// El primer nodo con rectángulo cuya etiqueta cumple la condición, en orden de lectura.
pub(crate) fn por_etiqueta(
    nodos: &[NodoAccesible],
    condicion: impl Fn(&str) -> bool,
) -> Option<&NodoAccesible> {
    nodos
        .iter()
        .find(|nodo| nodo.rect.is_some() && nodo.etiqueta.as_deref().is_some_and(&condicion))
}

/// El centro de lo que se ve de un control.
///
/// # Parámetros
/// - `recortado`: su rectángulo ya recortado por lo que lo contiene, como un panel con
///   desplazamiento.
/// - `pantalla`: la pantalla entera.
///
/// # Devuelve
/// El centro de la parte que cae dentro de la pantalla, o `None` si no se ve nada.
pub(crate) fn centro_visible(recortado: egui::Rect, pantalla: egui::Rect) -> Option<egui::Pos2> {
    let visible = recortado.intersect(pantalla);
    visible.is_positive().then(|| visible.center())
}

/// El árbol aplanado en JSON, con el nodo que tiene el foco del teclado.
pub(crate) fn a_json(nodos: &[NodoAccesible], foco: Option<u64>) -> serde_json::Value {
    let lista: Vec<serde_json::Value> = nodos
        .iter()
        .map(|nodo| {
            serde_json::json!({
                "id": nodo.id,
                "padre": nodo.padre,
                "rol": nodo.rol,
                "etiqueta": nodo.etiqueta,
                "valor": nodo.valor,
                "rect": nodo.rect.map(super::rect_a_json),
                "desactivado": nodo.desactivado,
                "marcado": nodo.marcado,
                "expandido": nodo.expandido,
                "seleccionado": nodo.seleccionado,
            })
        })
        .collect();
    serde_json::json!({ "foco": foco, "nodos": lista })
}
