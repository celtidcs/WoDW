//! # Una sesión de inspección
//!
//! Lleva el contexto de `egui`, la aplicación, el reloj simulado, la pantalla principal, las
//! ventanas secundarias (viewports) abiertas y lo que salió del último fotograma. Atiende cada
//! petición: la convierte en fotogramas de eventos, los ejecuta y compone la respuesta con el
//! estado resultante. No lee ni escribe la entrada y la salida estándar: eso lo hace
//! [`crate::bucle`].

use super::eventos::{self, Fotograma};
use super::peticion::{self, Avance, Destino, Orden};
use super::ventanas::{self, GuardiaInmediato, SalidaDeVentana, Ventanas};
use super::{accesibilidad, captura, pintado, png, texturas::Texturas};
use super::{AplicacionInspeccionable, CarpetaConfinada, CodigoDeFallo, Fallo, UltimoFotograma};
use serde_json::{json, Value};

/// Duración simulada de un fotograma, en segundos: sesenta por segundo, el `predicted_dt` que
/// `egui::RawInput` trae por omisión.
pub(crate) const DURACION_DEL_FOTOGRAMA: f32 = 1.0 / 60.0;

/// Fotogramas que se ejecutan al empezar, antes de la primera petición.
///
/// Las ventanas de `egui` necesitan un primer pase para medirse y un segundo para colocarse; con
/// dos, el primer estado ya describe la pantalla como la vería una persona.
const FOTOGRAMAS_INICIALES: usize = 2;

/// Pausa real entre fotogramas mientras se espera a los trabajos de fondo, para cederles el
/// procesador en lugar de girar en vacío.
const PAUSA_MIENTRAS_HAY_TRABAJOS: std::time::Duration = std::time::Duration::from_millis(5);

/// Fotogramas que se dejan correr después de pedir que un control se desplace a la vista: en el
/// primero el panel con desplazamiento aplica lo pedido y en el segundo se dibuja ya desplazado,
/// así que el último fotograma dice dónde ha quedado el control.
const FOTOGRAMAS_PARA_QUE_SE_VEA: usize = 2;

/// Color con que empieza una captura, antes de pintar nada encima: negro opaco, como el búfer
/// que limpia `eframe` cuando la aplicación no elige otro.
const FONDO_DE_LA_CAPTURA: egui::Color32 = egui::Color32::BLACK;

/// Una sesión de inspección sobre una aplicación concreta.
pub struct Sesion<A: AplicacionInspeccionable> {
    /// El contexto de `egui`, propio de la sesión.
    ctx: egui::Context,
    /// La aplicación inspeccionada.
    app: A,
    /// Tamaño de la pantalla principal simulada, en puntos.
    tamano: egui::Vec2,
    /// Reloj simulado, en segundos desde el arranque.
    tiempo: f64,
    /// Fotogramas ejecutados.
    fotogramas: u64,
    /// Última posición conocida del puntero en la ventana principal.
    puntero: Option<egui::Pos2>,
    /// Lo que salió del último fotograma de la ventana principal.
    ultimo: UltimoFotograma,
    /// Ventanas secundarias (viewports) abiertas en el último fotograma.
    ventanas: Ventanas,
    /// Las texturas vivas, para las capturas.
    texturas: Texturas,
    /// El último título pedido con `ViewportCommand::Title` en la ventana principal.
    titulo_ordenado: Option<String>,
    /// Dónde se pueden escribir las capturas.
    carpeta: Option<CarpetaConfinada>,
    /// Si se pidió salir.
    terminada: bool,
}

impl<A: AplicacionInspeccionable> Sesion<A> {
    /// Empieza una sesión y ejecuta los fotogramas iniciales.
    ///
    /// # Parámetros
    /// - `ctx`: el contexto en el que se construyó la aplicación; se le activa AccessKit y el
    ///   soporte de ventanas secundarias independientes.
    /// - `app`: la aplicación.
    /// - `tamano`: tamaño inicial de la pantalla principal, en puntos.
    /// - `carpeta`: dónde se pueden escribir capturas; sin carpeta, solo van en la respuesta.
    pub fn nueva(
        ctx: egui::Context,
        app: A,
        tamano: egui::Vec2,
        carpeta: Option<CarpetaConfinada>,
    ) -> Self {
        ctx.enable_accesskit();
        ctx.set_embed_viewports(false);
        let mut sesion = Self {
            ctx,
            app,
            tamano,
            tiempo: 0.0,
            fotogramas: 0,
            puntero: None,
            ultimo: UltimoFotograma::default(),
            ventanas: Ventanas::default(),
            texturas: Texturas::default(),
            titulo_ordenado: None,
            carpeta,
            terminada: false,
        };
        sesion.reproducir(eventos::vacios(FOTOGRAMAS_INICIALES));
        sesion
    }

    /// Si se pidió salir.
    pub fn terminada(&self) -> bool {
        self.terminada
    }

    /// La aplicación inspeccionada.
    pub fn app(&self) -> &A {
        &self.app
    }

    /// Atiende una línea del protocolo y devuelve la respuesta.
    ///
    /// Nunca falla: una línea que no se entiende recibe una respuesta de fallo y la sesión sigue.
    pub fn atender(&mut self, linea: &str) -> Value {
        let peticion = match peticion::leer_peticion(linea) {
            Ok(peticion) => peticion,
            Err(fallo) => {
                return json!({
                    "ok": false,
                    "referencia": peticion::referencia_de(linea),
                    "error": fallo.a_json(),
                })
            }
        };
        let salir = matches!(peticion.orden, Orden::Salir);
        match self.ejecutar(peticion.ventana, peticion.orden) {
            // La de salir es la última respuesta y no lleva el estado: tiene que caber en la
            // tubería de salida aunque nadie la lea, o el proceso no podría terminar de escribirla.
            Ok(resultado) if salir => json!({
                "ok": true,
                "referencia": peticion.referencia,
                "resultado": resultado,
            }),
            Ok(resultado) => json!({
                "ok": true,
                "referencia": peticion.referencia,
                "resultado": resultado,
                "estado": self.estado(),
            }),
            Err(fallo) => json!({
                "ok": false,
                "referencia": peticion.referencia,
                "error": fallo.a_json(),
                "estado": self.estado(),
            }),
        }
    }

    /// Ejecuta una orden sobre la ventana elegida (o la principal) y devuelve su resultado propio.
    fn ejecutar(&mut self, ventana: Option<String>, orden: Orden) -> Result<Value, Fallo> {
        match orden {
            Orden::Estado => {
                self.ventanas.resolver(ventana.as_deref())?;
                Ok(Value::Null)
            }
            Orden::Clic {
                destino,
                boton,
                veces,
            } => {
                let objetivo = self.ventanas.resolver(ventana.as_deref())?;
                let punto = self.resolver(&destino, objetivo)?;
                self.reproducir_en(objetivo, eventos::clic(punto, boton, veces));
                Ok(json!({ "punto": punto_a_json(punto) }))
            }
            Orden::MoverPuntero { destino } => {
                let objetivo = self.ventanas.resolver(ventana.as_deref())?;
                let punto = self.resolver(&destino, objetivo)?;
                self.reproducir_en(objetivo, eventos::mover(punto));
                Ok(json!({ "punto": punto_a_json(punto) }))
            }
            Orden::PasarPorEncima { destino, segundos } => {
                let objetivo = self.ventanas.resolver(ventana.as_deref())?;
                let punto = self.resolver(&destino, objetivo)?;
                self.reproducir_en(
                    objetivo,
                    eventos::pasar_por_encima(punto, fotogramas_para(segundos)),
                );
                Ok(json!({ "punto": punto_a_json(punto) }))
            }
            Orden::Arrastrar {
                desde,
                hasta,
                pasos,
                boton,
            } => {
                let objetivo = self.ventanas.resolver(ventana.as_deref())?;
                let inicio = self.resolver(&desde, objetivo)?;
                let fin = self.resolver(&hasta, objetivo)?;
                self.reproducir_en(objetivo, eventos::arrastre(inicio, fin, pasos, boton));
                Ok(json!({ "desde": punto_a_json(inicio), "hasta": punto_a_json(fin) }))
            }
            Orden::Tecla {
                tecla,
                modificadores,
            } => {
                let objetivo = self.ventanas.resolver(ventana.as_deref())?;
                self.reproducir_en(objetivo, eventos::tecla(tecla, modificadores));
                Ok(Value::Null)
            }
            Orden::Escribir { texto } => {
                let objetivo = self.ventanas.resolver(ventana.as_deref())?;
                self.reproducir_en(objetivo, eventos::escritura(&texto));
                Ok(Value::Null)
            }
            Orden::Rueda {
                destino,
                desplazamiento,
            } => {
                let objetivo = self.ventanas.resolver(ventana.as_deref())?;
                let punto = destino.map(|d| self.resolver(&d, objetivo)).transpose()?;
                self.reproducir_en(objetivo, eventos::rueda(punto, desplazamiento));
                Ok(Value::Null)
            }
            Orden::TamanoPantalla { tamano } => {
                let objetivo = self.ventanas.resolver(ventana.as_deref())?;
                if objetivo == egui::ViewportId::ROOT {
                    self.tamano = tamano;
                } else {
                    self.ventanas.fijar_tamano(objetivo, tamano);
                }
                self.reproducir(eventos::vacios(FOTOGRAMAS_INICIALES));
                Ok(Value::Null)
            }
            Orden::Avanzar(Avance::Fotogramas(cuantos)) => {
                self.reproducir(eventos::vacios(cuantos as usize));
                Ok(json!({ "fotogramas": cuantos }))
            }
            Orden::Avanzar(Avance::HastaReposo) => {
                let ejecutados = self.avanzar_hasta_el_reposo()?;
                Ok(json!({ "fotogramas": ejecutados }))
            }
            Orden::Esperar { segundos } => {
                let cuantos = fotogramas_para(segundos);
                self.reproducir(eventos::vacios(cuantos));
                Ok(json!({ "fotogramas": cuantos }))
            }
            Orden::Captura { archivo } => {
                let objetivo = self.ventanas.resolver(ventana.as_deref())?;
                self.captura(objetivo, archivo.as_deref())
            }
            Orden::CerrarVentana => {
                let objetivo = self.ventanas.resolver(ventana.as_deref())?;
                self.fotograma_en(objetivo, Vec::new(), vec![egui::ViewportEvent::Close]);
                self.fotograma(Vec::new());
                Ok(Value::Null)
            }
            Orden::Salir => {
                self.terminada = true;
                Ok(Value::Null)
            }
            Orden::Propia { nombre, datos } => {
                let resultado = self.app.accion_propia(&nombre, &datos).ok_or_else(|| {
                    Fallo::nuevo(
                        CodigoDeFallo::AccionDesconocida,
                        format!("la acción «{nombre}» no existe"),
                    )
                })??;
                self.avanzar_hasta_el_reposo()?;
                Ok(resultado)
            }
        }
    }

    /// Ejecuta una secuencia de fotogramas sobre la ventana principal.
    fn reproducir(&mut self, fotogramas: Vec<Fotograma>) {
        self.reproducir_en(egui::ViewportId::ROOT, fotogramas);
    }

    /// Ejecuta una secuencia de fotogramas entregando sus eventos a la ventana `objetivo`.
    fn reproducir_en(&mut self, objetivo: egui::ViewportId, fotogramas: Vec<Fotograma>) {
        for eventos in fotogramas {
            self.fotograma_en(objetivo, eventos, Vec::new());
        }
    }

    /// Ejecuta un fotograma sobre la ventana principal.
    fn fotograma(&mut self, eventos: Fotograma) {
        self.fotograma_en(egui::ViewportId::ROOT, eventos, Vec::new());
    }

    /// Ejecuta un fotograma entero (ventana principal y ventanas secundarias inmediatas y
    /// diferidas) entregando `eventos` y `eventos_de_ventana` a la ventana `objetivo`.
    fn fotograma_en(
        &mut self,
        objetivo: egui::ViewportId,
        eventos: Fotograma,
        eventos_de_ventana: Vec<egui::ViewportEvent>,
    ) {
        let (eventos_raiz, eventos_ventana_raiz, eventos_secundaria, eventos_ventana_secundaria) =
            if objetivo == egui::ViewportId::ROOT {
                if let Some(posicion) = ventanas::ultimo_puntero(&eventos) {
                    self.puntero = Some(posicion);
                }
                (eventos, eventos_de_ventana, Vec::new(), Vec::new())
            } else {
                (Vec::new(), Vec::new(), eventos, eventos_de_ventana)
            };

        self.tiempo += f64::from(DURACION_DEL_FOTOGRAMA);
        let tamanos_conocidos = self.ventanas.tamanos();
        let guardia = GuardiaInmediato::instalar(
            self.tiempo,
            objetivo,
            eventos_secundaria.clone(),
            eventos_ventana_secundaria.clone(),
            tamanos_conocidos.clone(),
        );

        let titulo_raiz = self
            .titulo_ordenado
            .clone()
            .or_else(|| self.app.titulo_de_la_ventana());
        let entrada_raiz = ventanas::construir_entrada(
            egui::ViewportId::ROOT,
            None,
            titulo_raiz,
            self.tamano,
            self.tiempo,
            eventos_raiz,
            eventos_ventana_raiz,
        );
        let app = &mut self.app;
        let mut salida = self.ctx.run_ui(entrada_raiz, |ui| app.fotograma(ui));
        let mut salidas_secundarias = guardia.recoger();

        // Ejecuta también las ventanas diferidas declaradas en el último fotograma.
        for (&id, vista) in &salida.viewport_output {
            if id == egui::ViewportId::ROOT {
                continue;
            }
            let Some(cb) = vista.viewport_ui_cb.as_ref() else {
                continue;
            };
            let tamano = ventanas::tamano_para_ventana(id, &vista.builder, &tamanos_conocidos);
            let (ev_vp, ev_win_vp) = if id == objetivo {
                (
                    eventos_secundaria.clone(),
                    eventos_ventana_secundaria.clone(),
                )
            } else {
                (Vec::new(), Vec::new())
            };
            let puntero_nuevo = ventanas::ultimo_puntero(&ev_vp);
            let entrada_vp = ventanas::construir_entrada(
                id,
                Some(vista.parent),
                vista.builder.title.clone(),
                tamano,
                self.tiempo,
                ev_vp,
                ev_win_vp,
            );
            let salida_vp = self.ctx.run_ui(entrada_vp, |ui| cb(ui));
            let zonas_vp = ventanas::zonas_emergentes_de(&self.ctx);
            salidas_secundarias.push(SalidaDeVentana {
                id,
                padre: vista.parent,
                clase: egui::ViewportClass::Deferred,
                titulo_del_constructor: vista.builder.title.clone(),
                tamano,
                salida: salida_vp,
                zonas_emergentes: zonas_vp,
                puntero_nuevo,
            });
        }

        // Consume todos los deltas de textura: el atlas de texturas es común al contexto.
        self.texturas
            .aplicar(std::mem::take(&mut salida.textures_delta));
        for secundaria in &mut salidas_secundarias {
            self.texturas
                .aplicar(std::mem::take(&mut secundaria.salida.textures_delta));
        }

        if let Some(vista_raiz) = salida.viewport_output.get(&egui::ViewportId::ROOT) {
            for orden in &vista_raiz.commands {
                match orden {
                    egui::ViewportCommand::Title(titulo) => {
                        self.titulo_ordenado = Some(titulo.clone());
                    }
                    egui::ViewportCommand::InnerSize(nuevo) => {
                        self.tamano = *nuevo;
                    }
                    _ => {}
                }
            }
        }

        let zonas_emergentes = ventanas::zonas_emergentes_de(&self.ctx);
        self.ultimo = UltimoFotograma::nuevo(
            salida.shapes,
            salida.platform_output.accesskit_update,
            salida.pixels_per_point,
            zonas_emergentes,
        );
        self.ventanas.integrar(salidas_secundarias);
        self.fotogramas += 1;
    }

    /// Avanza hasta que la aplicación no tenga trabajos de fondo pendientes.
    ///
    /// Ejecuta al menos un fotograma, para que se vea lo que acaba de pedirse.
    ///
    /// # Errores
    /// [`CodigoDeFallo::TiempoAgotado`] si pasa el tope de la aplicación
    /// ([`AplicacionInspeccionable::tiempo_maximo_hasta_el_reposo`]).
    fn avanzar_hasta_el_reposo(&mut self) -> Result<u64, Fallo> {
        let inicio = std::time::Instant::now();
        let tope = self.app.tiempo_maximo_hasta_el_reposo();
        let mut ejecutados = 0;
        loop {
            self.fotograma(Vec::new());
            ejecutados += 1;
            if !self.app.trabajos_pendientes() {
                // Uno más, para que el resultado recogido en este fotograma quede pintado.
                self.fotograma(Vec::new());
                return Ok(ejecutados + 1);
            }
            if inicio.elapsed() > tope {
                return Err(Fallo::nuevo(
                    CodigoDeFallo::TiempoAgotado,
                    format!("siguen trabajos pendientes tras {} ms", tope.as_millis()),
                ));
            }
            std::thread::sleep(PAUSA_MIENTRAS_HAY_TRABAJOS);
        }
    }

    /// El último fotograma y el tamaño de una ventana abierta.
    fn datos_de_ventana(
        &self,
        ventana: egui::ViewportId,
    ) -> Option<(&UltimoFotograma, egui::Vec2)> {
        if ventana == egui::ViewportId::ROOT {
            Some((&self.ultimo, self.tamano))
        } else {
            self.ventanas
                .obtener(ventana)
                .map(|secundaria| (&secundaria.ultimo, secundaria.tamano))
        }
    }

    /// El árbol de accesibilidad aplanado del último fotograma de una ventana.
    fn nodos_de(&self, ventana: egui::ViewportId) -> Vec<accesibilidad::NodoAccesible> {
        self.datos_de_ventana(ventana)
            .and_then(|(ultimo, _)| ultimo.arbol())
            .map(accesibilidad::aplanar)
            .unwrap_or_default()
    }

    /// Convierte un destino en un punto de la ventana `objetivo`, mirando su último fotograma.
    ///
    /// # Errores
    /// [`CodigoDeFallo::ElementoNoEncontrado`] si el elemento no está o no tiene rectángulo.
    fn resolver(
        &mut self,
        destino: &Destino,
        objetivo: egui::ViewportId,
    ) -> Result<egui::Pos2, Fallo> {
        let no_esta = |que: String| {
            Fallo::nuevo(
                CodigoDeFallo::ElementoNoEncontrado,
                format!("{que} no está en el último fotograma"),
            )
        };
        let nodos = self.nodos_de(objetivo);
        let nodo = match destino {
            Destino::Punto(punto) => return Ok(*punto),
            Destino::Texto(buscado) => {
                let formas = self
                    .datos_de_ventana(objetivo)
                    .map(|(ultimo, _)| ultimo.formas())
                    .unwrap_or(&[]);
                let textos = pintado::textos_pintados(formas);
                return pintado::centro_del_texto(&textos, buscado)
                    .ok_or_else(|| no_esta(format!("ningún texto contiene «{buscado}»")));
            }
            Destino::Nodo(id) => accesibilidad::por_id(&nodos, *id)
                .ok_or_else(|| no_esta(format!("el elemento {id}")))?,
            Destino::Etiqueta(etiqueta) => {
                accesibilidad::por_etiqueta(&nodos, |texto| texto == etiqueta)
                    .ok_or_else(|| no_esta(format!("la etiqueta «{etiqueta}»")))?
            }
            Destino::EtiquetaQueContiene(parte) => {
                accesibilidad::por_etiqueta(&nodos, |texto| texto.contains(parte.as_str()))
                    .ok_or_else(|| no_esta(format!("una etiqueta con «{parte}»")))?
            }
        };
        if nodo.rect.is_none() {
            return Err(no_esta(format!("el rectángulo del elemento {}", nodo.id)));
        }
        let id = nodo.id;
        let tamano = self
            .datos_de_ventana(objetivo)
            .map(|(_, tamano)| tamano)
            .unwrap_or(self.tamano);
        if let Some(punto) = centro_de_lo_visible(&self.ctx, objetivo, tamano, id) {
            return Ok(punto);
        }
        // No se ve nada de él, porque un panel con desplazamiento lo deja fuera: se le pide a
        // `egui` que lo desplace a la vista, como haría un lector de pantalla, y se vuelve a mirar.
        self.fotograma_en(objetivo, eventos::pedir_que_se_vea(id), Vec::new());
        self.reproducir_en(objetivo, eventos::vacios(FOTOGRAMAS_PARA_QUE_SE_VEA));
        centro_de_lo_visible(&self.ctx, objetivo, tamano, id).ok_or_else(|| {
            Fallo::nuevo(
                CodigoDeFallo::ElementoFueraDeLaVista,
                format!("el elemento {id} no se ve y no se pudo desplazar hasta él"),
            )
        })
    }

    /// Lo visible del último fotograma, en JSON.
    pub(crate) fn estado(&self) -> Value {
        let nodos = self.nodos_de(egui::ViewportId::ROOT);
        let foco = self.ultimo.arbol().map(|arbol| arbol.focus.0);
        let textos = pintado::textos_pintados(self.ultimo.formas());
        let titulo = self
            .titulo_ordenado
            .clone()
            .or_else(|| self.app.titulo_de_la_ventana());
        json!({
            "fotograma": self.fotogramas,
            "tiempo": self.tiempo,
            "pantalla": { "ancho": self.tamano.x, "alto": self.tamano.y },
            "puntero": self.puntero.map(punto_a_json),
            "titulo_de_la_ventana": titulo,
            "accesibilidad": accesibilidad::a_json(&nodos, foco),
            "textos": pintado::a_json(&textos),
            "emergentes": pintado::textos_dentro_de(&textos, self.ultimo.zonas_emergentes()),
            "trabajos_pendientes": self.app.trabajos_pendientes(),
            "aplicacion": self.app.estado_propio(&self.ultimo),
            "ventanas": self.ventanas.a_json(),
        })
    }

    /// Pinta la pantalla principal del último fotograma por software.
    #[cfg(test)]
    pub(crate) fn imagen_de_la_pantalla(&self) -> super::texturas::Imagen {
        self.imagen_de_la_ventana(egui::ViewportId::ROOT)
    }

    /// Pinta el último fotograma de la ventana `objetivo` por software.
    pub(crate) fn imagen_de_la_ventana(
        &self,
        objetivo: egui::ViewportId,
    ) -> super::texturas::Imagen {
        let (ultimo, tamano) = self
            .datos_de_ventana(objetivo)
            .unwrap_or((&self.ultimo, self.tamano));
        let escala = ultimo.pixeles_por_punto().max(f32::MIN_POSITIVE);
        let primitivas = self.ctx.tessellate(ultimo.formas().to_vec(), escala);
        let ancho = (tamano.x * escala).round() as usize;
        let alto = (tamano.y * escala).round() as usize;
        captura::pintar(
            &primitivas,
            &self.texturas,
            ancho,
            alto,
            escala,
            FONDO_DE_LA_CAPTURA,
        )
    }

    /// La captura en PNG de la ventana `objetivo`: en Base64 o en un archivo de la carpeta.
    fn captura(&self, objetivo: egui::ViewportId, archivo: Option<&str>) -> Result<Value, Fallo> {
        let imagen = self.imagen_de_la_ventana(objetivo);
        let (ancho, alto) = (imagen.ancho() as u32, imagen.alto() as u32);
        let bytes = png::codificar_png(ancho, alto, &imagen.rgba());
        let Some(archivo) = archivo else {
            return Ok(json!({ "ancho": ancho, "alto": alto, "png_base64": png::base64(&bytes) }));
        };
        let carpeta = self.carpeta.as_ref().ok_or_else(|| {
            Fallo::nuevo(
                CodigoDeFallo::RutaNoPermitida,
                "esta sesión no tiene carpeta autorizada para escribir",
            )
        })?;
        carpeta.escribir(archivo, &bytes)?;
        Ok(json!({ "ancho": ancho, "alto": alto, "archivo": archivo, "bytes": bytes.len() }))
    }
}

/// El centro de la parte del control `id` que se vio en el último fotograma de la ventana
/// `ventana` en `ctx`, con un tamaño de `tamano` puntos.
///
/// Al terminar cada fotograma, `egui` deja en `prev_pass` los controles que acaba de dibujar,
/// cada uno con su rectángulo recortado por lo que lo contiene (`interact_rect`). El
/// identificador del nodo de accesibilidad es el valor del `egui::Id` del control.
///
/// # Devuelve
/// `None` si no se ve nada de él o si `egui` no lo registró como control.
fn centro_de_lo_visible(
    ctx: &egui::Context,
    ventana: egui::ViewportId,
    tamano: egui::Vec2,
    id: u64,
) -> Option<egui::Pos2> {
    let pantalla = egui::Rect::from_min_size(egui::Pos2::ZERO, tamano);
    let recortado = ctx.viewport_for(ventana, |vista| {
        vista
            .prev_pass
            .widgets
            .layers()
            .flat_map(|(_, controles)| controles.iter())
            .find(|control| control.id.value() == id)
            .map(|control| control.interact_rect)
    })?;
    accesibilidad::centro_visible(recortado, pantalla)
}

/// Cuántos fotogramas cubren `segundos` del reloj simulado.
fn fotogramas_para(segundos: f64) -> usize {
    (segundos / f64::from(DURACION_DEL_FOTOGRAMA))
        .ceil()
        .max(1.0) as usize
}

/// Un punto en JSON.
pub(crate) fn punto_a_json(punto: egui::Pos2) -> Value {
    json!({ "x": super::redondear(punto.x), "y": super::redondear(punto.y) })
}
