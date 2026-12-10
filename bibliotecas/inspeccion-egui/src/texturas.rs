//! # Texturas de la sesión
//!
//! Un pintor de verdad (la GPU) recibe en cada fotograma los cambios de textura: el atlas de las
//! fuentes entero al principio, trozos de él cuando aparece una letra nueva, las imágenes que
//! carga la aplicación y las que libera. Para pintar una captura por software hace falta llevar
//! esa misma cuenta, y es lo que hace [`Texturas`].

use std::collections::{HashMap, HashSet};

/// Una imagen en memoria con colores premultiplicados, como los guarda `egui`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Imagen {
    /// Ancho, en píxeles.
    ancho: usize,
    /// Alto, en píxeles.
    alto: usize,
    /// Píxeles fila a fila, de arriba abajo.
    pixeles: Vec<egui::Color32>,
    /// Opciones de filtrado y repetición con que `egui` pide muestrear esta textura.
    opciones: egui::TextureOptions,
}

impl Imagen {
    /// Una imagen de un solo color, con filtrado lineal por omisión.
    pub(crate) fn lisa(ancho: usize, alto: usize, color: egui::Color32) -> Self {
        Self::lisa_con_opciones(ancho, alto, color, egui::TextureOptions::LINEAR)
    }

    /// Una imagen de un solo color con las opciones de textura indicadas.
    pub(crate) fn lisa_con_opciones(
        ancho: usize,
        alto: usize,
        color: egui::Color32,
        opciones: egui::TextureOptions,
    ) -> Self {
        Self {
            ancho,
            alto,
            pixeles: vec![color; ancho * alto],
            opciones,
        }
    }

    /// Ancho, en píxeles.
    pub(crate) fn ancho(&self) -> usize {
        self.ancho
    }

    /// Alto, en píxeles.
    pub(crate) fn alto(&self) -> usize {
        self.alto
    }

    /// Opciones de muestreo de esta imagen.
    pub(crate) fn opciones(&self) -> egui::TextureOptions {
        self.opciones
    }

    /// El color de un píxel, o `None` fuera de la imagen.
    pub(crate) fn pixel(&self, x: usize, y: usize) -> Option<egui::Color32> {
        (x < self.ancho && y < self.alto).then(|| self.pixeles[y * self.ancho + x])
    }

    /// Cambia el color de un píxel; fuera de la imagen no hace nada.
    pub(crate) fn poner(&mut self, x: usize, y: usize, color: egui::Color32) {
        if x < self.ancho && y < self.alto {
            self.pixeles[y * self.ancho + x] = color;
        }
    }

    /// Los píxeles como bytes RGBA, cuatro por píxel.
    pub(crate) fn rgba(&self) -> Vec<u8> {
        self.pixeles
            .iter()
            .flat_map(|color| color.to_array())
            .collect()
    }

    /// Copia `parche` encima, con su esquina superior izquierda en `(x, y)`.
    fn pegar(&mut self, parche: &Imagen, x: usize, y: usize) {
        for fila in 0..parche.alto {
            for columna in 0..parche.ancho {
                self.poner(
                    x + columna,
                    y + fila,
                    parche.pixeles[fila * parche.ancho + columna],
                );
            }
        }
    }

    /// Convierte una imagen de `egui` conservando sus opciones de muestreo.
    fn desde(imagen: &egui::ImageData, opciones: egui::TextureOptions) -> Self {
        match imagen {
            egui::ImageData::Color(color) => Self {
                ancho: color.size[0],
                alto: color.size[1],
                pixeles: color.pixels.clone(),
                opciones,
            },
        }
    }
}

/// Las texturas vivas de la sesión, al día con los cambios de cada fotograma.
#[derive(Debug, Default)]
pub(crate) struct Texturas {
    /// Cada textura por su identificador.
    imagenes: HashMap<egui::TextureId, Imagen>,
    /// Las que el fotograma anterior pidió liberar: se retiran al llegar el siguiente, porque
    /// las formas de ese fotograma todavía podían usarlas.
    por_liberar: HashSet<egui::TextureId>,
}

impl Texturas {
    /// Aplica los cambios de textura de un fotograma y los consume.
    ///
    /// Consumirlos no es opcional: `egui` comprueba al destruir un `TexturesDelta` que nadie se
    /// haya olvidado de aplicarlo.
    pub(crate) fn aplicar(&mut self, mut cambios: egui::TexturesDelta) {
        for id in self.por_liberar.drain() {
            self.imagenes.remove(&id);
        }
        for (id, parches) in cambios.set.drain() {
            for parche in parches {
                let imagen = Imagen::desde(&parche.image, parche.options);
                match parche.pos {
                    None => {
                        self.imagenes.insert(id, imagen);
                    }
                    Some([x, y]) => {
                        if let Some(destino) = self.imagenes.get_mut(&id) {
                            destino.opciones = parche.options;
                            destino.pegar(&imagen, x, y);
                        }
                    }
                }
            }
        }
        self.por_liberar.extend(cambios.free.drain());
    }

    /// La textura con ese identificador, si sigue viva.
    pub(crate) fn imagen(&self, id: egui::TextureId) -> Option<&Imagen> {
        self.imagenes.get(&id)
    }
}
