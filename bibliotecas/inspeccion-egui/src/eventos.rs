//! # Gestos traducidos a eventos de `egui`
//!
//! Una persona no hace clic en un fotograma: lleva el ratón, lo pulsa y lo suelta, y entre una
//! cosa y otra la pantalla se redibuja. Aquí cada gesto se convierte en la **secuencia de
//! fotogramas** que lo reproduce, cada uno con sus eventos. Es lógica pura: no ejecuta nada.
//!
//! ## Por qué un clic son cinco fotogramas
//!
//! En `egui` 0.37 un `Response::clicked()` se decide al soltar, con la pulsación y la suelta a
//! menos de `max_click_dist` (6 puntos) y `max_click_duration` (0,8 s) una de otra
//! (`egui::input_state::InputOptions`). El acierto sobre un control se calcula con los
//! rectángulos del fotograma **anterior**, así que antes de pulsar hace falta un fotograma con el
//! puntero ya encima, y otro vacío para que lo que dependa del paso del ratón (un resalte, un
//! lienzo que registra dónde está el cursor) lo vea antes de la pulsación. Tras la suelta va un
//! fotograma más, para que el estado devuelto muestre ya el efecto del clic y no el de antes.

/// Eventos de un fotograma.
pub(crate) type Fotograma = Vec<egui::Event>;

/// Fotogramas vacíos tras girar la rueda.
///
/// `egui` reparte el desplazamiento de la rueda en varios fotogramas (`smooth_scroll_delta`);
/// diez, a sesenta por segundo, cubren de sobra ese reparto.
pub(crate) const FOTOGRAMAS_TRAS_LA_RUEDA: usize = 10;

/// Un evento de botón del ratón sin modificadores.
fn boton(posicion: egui::Pos2, boton: egui::PointerButton, pulsado: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: posicion,
        button: boton,
        pressed: pulsado,
        modifiers: egui::Modifiers::default(),
    }
}

/// Uno o varios clics seguidos en el mismo punto.
///
/// # Parámetros
/// - `posicion`: dónde, en puntos.
/// - `con`: qué botón.
/// - `veces`: cuántas pulsaciones; dos es un doble clic, porque cada par pulsar-soltar dista un
///   fotograma del siguiente, muy por debajo de `max_double_click_delay` (0,3 s).
pub(crate) fn clic(posicion: egui::Pos2, con: egui::PointerButton, veces: u8) -> Vec<Fotograma> {
    let mut fotogramas = vec![vec![egui::Event::PointerMoved(posicion)], Vec::new()];
    for _ in 0..veces.max(1) {
        fotogramas.push(vec![boton(posicion, con, true)]);
        fotogramas.push(vec![boton(posicion, con, false)]);
    }
    fotogramas.push(Vec::new());
    fotogramas
}

/// Llevar el puntero a un punto.
pub(crate) fn mover(posicion: egui::Pos2) -> Vec<Fotograma> {
    vec![vec![egui::Event::PointerMoved(posicion)], Vec::new()]
}

/// Llevar el puntero a un punto y dejarlo quieto durante varios fotogramas.
///
/// # Parámetros
/// - `posicion`: dónde.
/// - `fotogramas_quieto`: cuántos fotogramas sin entrada siguen al movimiento.
pub(crate) fn pasar_por_encima(posicion: egui::Pos2, fotogramas_quieto: usize) -> Vec<Fotograma> {
    let mut fotogramas = vec![vec![egui::Event::PointerMoved(posicion)]];
    fotogramas.extend(std::iter::repeat_with(Vec::new).take(fotogramas_quieto.max(1)));
    fotogramas
}

/// Pulsar en `desde`, mover en `pasos` tramos iguales y soltar en `hasta`.
pub(crate) fn arrastre(
    desde: egui::Pos2,
    hasta: egui::Pos2,
    pasos: u32,
    con: egui::PointerButton,
) -> Vec<Fotograma> {
    let pasos = pasos.max(1);
    let mut fotogramas = vec![
        vec![egui::Event::PointerMoved(desde)],
        Vec::new(),
        vec![boton(desde, con, true)],
    ];
    for paso in 1..=pasos {
        let fraccion = paso as f32 / pasos as f32;
        fotogramas.push(vec![egui::Event::PointerMoved(desde.lerp(hasta, fraccion))]);
    }
    fotogramas.push(vec![boton(hasta, con, false)]);
    fotogramas.push(Vec::new());
    fotogramas
}

/// Pulsar y soltar una tecla, con los modificadores mantenidos mientras está pulsada.
///
/// `egui` 0.37 no lleva los modificadores en `RawInput`: los toma de los eventos
/// `ModifiersChanged`, así que se anuncian antes de la tecla y se retiran después.
pub(crate) fn tecla(tecla: egui::Key, modificadores: egui::Modifiers) -> Vec<Fotograma> {
    let evento = |pulsada| egui::Event::Key {
        key: tecla,
        physical_key: Some(tecla),
        pressed: pulsada,
        repeat: false,
        modifiers: modificadores,
    };
    vec![
        vec![egui::Event::ModifiersChanged(modificadores), evento(true)],
        vec![
            evento(false),
            egui::Event::ModifiersChanged(egui::Modifiers::default()),
        ],
        Vec::new(),
    ]
}

/// Escribir un texto en el control que tenga el foco.
pub(crate) fn escritura(texto: &str) -> Vec<Fotograma> {
    vec![vec![egui::Event::Text(texto.to_string())], Vec::new()]
}

/// Girar la rueda, con el puntero antes en `posicion` si se da.
pub(crate) fn rueda(posicion: Option<egui::Pos2>, desplazamiento: egui::Vec2) -> Vec<Fotograma> {
    let mut primero = Vec::new();
    if let Some(posicion) = posicion {
        primero.push(egui::Event::PointerMoved(posicion));
    }
    let mut fotogramas = vec![primero, Vec::new()];
    fotogramas.push(vec![egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: desplazamiento,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::default(),
    }]);
    fotogramas.extend(std::iter::repeat_with(Vec::new).take(FOTOGRAMAS_TRAS_LA_RUEDA));
    fotogramas
}

/// Un fotograma que pide a `egui`, como lo haría un lector de pantalla, que desplace hasta la
/// vista el control `id` del árbol de accesibilidad.
pub(crate) fn pedir_que_se_vea(id: u64) -> Fotograma {
    let peticion = egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::ScrollIntoView,
        target_tree: egui::accesskit::TreeId::ROOT,
        target_node: egui::accesskit::NodeId::from(id),
        data: None,
    };
    vec![egui::Event::AccessKitActionRequest(peticion)]
}

/// Fotogramas vacíos.
pub(crate) fn vacios(cuantos: usize) -> Vec<Fotograma> {
    std::iter::repeat_with(Vec::new).take(cuantos).collect()
}
