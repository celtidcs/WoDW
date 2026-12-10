//! # Textos pintados en el último fotograma
//!
//! El árbol de accesibilidad no lo cuenta todo: lo que una aplicación pinta a mano con el
//! `Painter` (las tarjetas de un lienzo, un gráfico, un texto atenuado) no tiene nodo. Aquí se
//! recorren las formas que salieron del fotograma y se recogen sus textos con el rectángulo donde
//! quedaron y la opacidad con que se pintaron. Es lógica pura sobre la salida de `egui`.

use egui::epaint::{ClippedShape, TextShape};

/// Un texto tal como quedó pintado.
#[derive(Debug, Clone, PartialEq)]
pub struct TextoPintado {
    /// El texto, sin los espacios de los extremos.
    pub texto: String,
    /// Dónde quedó, en puntos de la interfaz.
    pub rect: egui::Rect,
    /// El recorte que se le aplicó: lo que cae fuera no se ve.
    pub recorte: egui::Rect,
    /// Opacidad efectiva, de 0 (invisible) a 1 (opaco).
    pub opacidad: f32,
}

/// Recoge los textos visibles: no vacíos y con alguna parte dentro de su recorte.
pub fn textos_pintados(formas: &[ClippedShape]) -> Vec<TextoPintado> {
    let mut recogidos = Vec::new();
    for forma in formas {
        recorrer(&forma.shape, forma.clip_rect, &mut recogidos);
    }
    recogidos
}

/// Recorre una forma, que puede contener otras, acumulando sus textos.
fn recorrer(forma: &egui::Shape, recorte: egui::Rect, recogidos: &mut Vec<TextoPintado>) {
    match forma {
        egui::Shape::Text(texto) => {
            let escrito = texto.galley.text().trim();
            let rect = rect_del_texto(texto);
            if !escrito.is_empty() && rect.intersects(recorte) {
                recogidos.push(TextoPintado {
                    texto: escrito.to_string(),
                    rect,
                    recorte,
                    opacidad: opacidad_del_texto(texto),
                });
            }
        }
        egui::Shape::Vec(formas) => {
            for interior in formas {
                recorrer(interior, recorte, recogidos);
            }
        }
        _ => {}
    }
}

/// El rectángulo de un texto en pantalla.
pub(crate) fn rect_del_texto(texto: &TextShape) -> egui::Rect {
    texto.galley.rect.translate(texto.pos.to_vec2())
}

/// Opacidad efectiva de un texto, de 0 a 1.
///
/// `egui` deja el color de cada letra en los vértices de la malla de su galería, y al atenuar un
/// `Painter` multiplica ahí el alfa; un color impuesto (`override_text_color`) manda sobre los
/// vértices, y `opacity_factor` se aplica encima de todo al teselar. Se toma el alfa mayor, que
/// es el de las letras: los vértices transparentes son de adornos como el subrayado vacío.
pub(crate) fn opacidad_del_texto(texto: &TextShape) -> f32 {
    /// Alfa de un color opaco.
    const ALFA_OPACO: f32 = 255.0;

    let alfa = match texto.override_text_color {
        Some(color) => color.a(),
        None => texto
            .galley
            .rows
            .iter()
            .flat_map(|fila| fila.row.visuals.mesh.vertices.iter())
            .map(|vertice| vertice.color.a())
            .max()
            .unwrap_or(0),
    };
    (alfa as f32 / ALFA_OPACO) * texto.opacity_factor
}

/// El centro del primer texto pintado que contiene `buscado`.
pub(crate) fn centro_del_texto(textos: &[TextoPintado], buscado: &str) -> Option<egui::Pos2> {
    textos
        .iter()
        .find(|texto| texto.texto.contains(buscado))
        .map(|texto| texto.rect.intersect(texto.recorte).center())
}

/// Los textos pintados dentro de alguno de los rectángulos dados.
///
/// Sirve para los textos emergentes: `egui` los pinta en capas propias, y basta saber dónde
/// están esas capas para reconocer sus textos.
pub(crate) fn textos_dentro_de(textos: &[TextoPintado], zonas: &[egui::Rect]) -> Vec<String> {
    textos
        .iter()
        .filter(|texto| zonas.iter().any(|zona| zona.contains(texto.rect.center())))
        .map(|texto| texto.texto.clone())
        .collect()
}

/// La lista de textos en JSON.
pub(crate) fn a_json(textos: &[TextoPintado]) -> serde_json::Value {
    textos
        .iter()
        .map(|texto| {
            serde_json::json!({
                "texto": texto.texto,
                "rect": super::rect_a_json(texto.rect),
                "opacidad": super::redondear(texto.opacidad),
            })
        })
        .collect()
}
