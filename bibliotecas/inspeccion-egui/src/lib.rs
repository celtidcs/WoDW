//! Inspecciona cualquier aplicación hecha con `egui` sin ventana ni tarjeta gráfica.
//!
//! La aplicación se ejecuta entera dentro de una [`Sesion`], con un reloj simulado y una pantalla
//! del tamaño que se pida, y se gobierna por JSON: una petición por línea y una respuesta por
//! línea. Sirve para que un programa (un guion de pruebas, un agente) pruebe la aplicación como lo
//! haría una persona: mira lo que hay en pantalla, pulsa, arrastra, teclea, espera y captura la
//! imagen. Solo depende de `egui`, `serde_json` y la biblioteca estándar.
//!
//! Uso. La aplicación se enchufa implementando [`AplicacionInspeccionable`]: dibuja su fotograma,
//! añade al estado lo que solo ella sabe y atiende las acciones que la biblioteca no conoce. Con
//! ella se crea una [`Sesion`] y se pasa a [`bucle::atender`] junto a la entrada y la salida
//! estándar. Las capturas y los archivos que escriba la aplicación quedan dentro de una
//! [`CarpetaConfinada`].
//!
//! Errores. Ninguna petición hace caer el proceso: una línea que no se entiende, una ruta que sale
//! de la carpeta o un control que no se ve reciben una respuesta con un [`Fallo`], cuyo
//! [`CodigoDeFallo`] es estable. Solo los fallos de leer la entrada o escribir la salida terminan
//! el bucle.

#![deny(missing_docs)]
#![forbid(unsafe_code)]
// Ningún fallo puede acabar en pánico fuera de las pruebas: un programa compilado con
// panic = "abort" se cerraría entero por una petición mal formada.
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]
#![cfg_attr(test, deny(dead_code, unused_imports, unused_mut, unused_variables))]

mod accesibilidad;
pub mod bucle;
mod captura;
mod eventos;
mod fallo;
mod peticion;
pub mod pintado;
mod png;
mod rutas;
mod sesion;
mod texturas;
mod ventanas;

pub use fallo::{CodigoDeFallo, Fallo};
pub use rutas::CarpetaConfinada;
pub use sesion::Sesion;

/// Lo más que se espera por omisión, en tiempo real, a que terminen los trabajos de fondo de la
/// aplicación tras una petición.
///
/// Diez segundos dejan margen a un trabajo de disco lento (abrir o guardar un documento grande
/// tarda poco más de un segundo) sin que un trabajo atascado deje colgado a quien inspecciona.
/// Cada aplicación puede fijar el suyo con
/// [`AplicacionInspeccionable::tiempo_maximo_hasta_el_reposo`].
pub const TIEMPO_MAXIMO_HASTA_EL_REPOSO_POR_DEFECTO: std::time::Duration =
    std::time::Duration::from_secs(10);

/// Lo que una aplicación de `egui` tiene que ofrecer para que la inspeccionen.
pub trait AplicacionInspeccionable {
    /// Dibuja un fotograma entero, exactamente como lo haría dentro de su ventana.
    fn fotograma(&mut self, ui: &mut egui::Ui);

    /// Lo que solo la aplicación sabe de su estado, para añadirlo a la respuesta.
    ///
    /// # Parámetros
    /// - `ultimo`: lo que salió del último fotograma, por si hace falta cruzarlo con el estado.
    fn estado_propio(&self, ultimo: &UltimoFotograma) -> serde_json::Value;

    /// Atiende una acción que la biblioteca no conoce.
    ///
    /// # Parámetros
    /// - `nombre`: el valor de `accion`.
    /// - `datos`: la petición entera.
    ///
    /// # Devuelve
    /// `None` si la aplicación tampoco la conoce; si no, su resultado o su fallo. Tras una acción
    /// propia, la sesión avanza hasta que no queden trabajos pendientes.
    fn accion_propia(
        &mut self,
        nombre: &str,
        datos: &serde_json::Value,
    ) -> Option<Result<serde_json::Value, Fallo>>;

    /// Si quedan trabajos de fondo cuyo resultado aún no se ve en pantalla.
    fn trabajos_pendientes(&self) -> bool;

    /// El título que tendría la ventana, si la aplicación lo fija al crearla y no por órdenes
    /// de `egui`. Las órdenes `ViewportCommand::Title` que dé después mandan sobre este.
    fn titulo_de_la_ventana(&self) -> Option<String> {
        None
    }

    /// Lo más que se espera, en tiempo real, a que terminen sus trabajos de fondo tras una
    /// petición. Pasado ese tiempo, la respuesta es el fallo `tiempo_agotado`.
    ///
    /// Por omisión, [`TIEMPO_MAXIMO_HASTA_EL_REPOSO_POR_DEFECTO`].
    fn tiempo_maximo_hasta_el_reposo(&self) -> std::time::Duration {
        TIEMPO_MAXIMO_HASTA_EL_REPOSO_POR_DEFECTO
    }
}

/// Lo que salió del último fotograma y hace falta para describirlo o pintarlo.
#[derive(Debug, Default)]
pub struct UltimoFotograma {
    /// Las formas pintadas, con su recorte.
    formas: Vec<egui::epaint::ClippedShape>,
    /// El árbol de accesibilidad, si `egui` lo generó.
    arbol: Option<egui::accesskit::TreeUpdate>,
    /// Escala de puntos a píxeles.
    pixeles_por_punto: f32,
    /// Dónde están las capas de los textos emergentes.
    zonas_emergentes: Vec<egui::Rect>,
}

impl UltimoFotograma {
    /// Reúne lo que sale de un fotograma.
    pub(crate) fn nuevo(
        formas: Vec<egui::epaint::ClippedShape>,
        arbol: Option<egui::accesskit::TreeUpdate>,
        pixeles_por_punto: f32,
        zonas_emergentes: Vec<egui::Rect>,
    ) -> Self {
        Self {
            formas,
            arbol,
            pixeles_por_punto,
            zonas_emergentes,
        }
    }

    /// Las formas pintadas.
    pub fn formas(&self) -> &[egui::epaint::ClippedShape] {
        &self.formas
    }

    /// El árbol de accesibilidad.
    pub fn arbol(&self) -> Option<&egui::accesskit::TreeUpdate> {
        self.arbol.as_ref()
    }

    /// Escala de puntos a píxeles.
    pub fn pixeles_por_punto(&self) -> f32 {
        self.pixeles_por_punto
    }

    /// Dónde están las capas de los textos emergentes.
    pub fn zonas_emergentes(&self) -> &[egui::Rect] {
        &self.zonas_emergentes
    }
}

/// Decimales con que se redondean las medidas de la respuesta.
///
/// Dos decimales de punto son una centésima de píxel: más precisión que eso solo añade ruido de
/// coma flotante a la respuesta.
const ESCALA_DEL_REDONDEO: f64 = 100.0;

/// Redondea una medida para la respuesta.
pub fn redondear(valor: f32) -> f64 {
    (f64::from(valor) * ESCALA_DEL_REDONDEO).round() / ESCALA_DEL_REDONDEO
}

/// Un rectángulo en JSON: esquinas y centro.
pub fn rect_a_json(rect: egui::Rect) -> serde_json::Value {
    serde_json::json!({
        "x0": redondear(rect.min.x),
        "y0": redondear(rect.min.y),
        "x1": redondear(rect.max.x),
        "y1": redondear(rect.max.y),
        "centro": { "x": redondear(rect.center().x), "y": redondear(rect.center().y) },
    })
}

#[cfg(test)]
mod pruebas;

#[cfg(test)]
mod pruebas_de_la_vista;

#[cfg(test)]
mod pruebas_de_ventanas;
