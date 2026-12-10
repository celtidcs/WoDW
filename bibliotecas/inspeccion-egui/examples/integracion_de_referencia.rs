//! Integración de referencia de inspeccion-egui: la forma única de conectar la biblioteca a una
//! aplicación hecha con egui.
//!
//! El módulo `inspeccion` es el que copia cada programa: lee los argumentos, prepara la carpeta
//! autorizada, envuelve la aplicación en un adaptador que implementa `AplicacionInspeccionable` y
//! atiende el protocolo por la entrada y la salida estándar. La aplicación de ejemplo, un contador
//! y un campo de texto, está en el módulo `aplicacion` y no sabe nada de la inspección.
//!
//! Al ejecutarlo con `cargo run --example integracion_de_referencia -- --inspeccion --carpeta
//! <ruta>` atiende peticiones JSON, una por línea, hasta que se cierra la entrada o se pide salir.
//! Sin `--inspeccion` solo explica cómo lanzarlo: la biblioteca no abre ventanas.

/// La aplicación de ejemplo, tal como sería sin inspección: un contador y un campo de texto.
mod aplicacion {
    /// Rótulo del botón que suma uno al contador.
    pub const ROTULO_DE_SUMAR: &str = "Sumar uno";

    /// Estado de la aplicación de ejemplo.
    #[derive(Default)]
    pub struct AppDeEjemplo {
        /// Cuántas veces se ha pulsado el botón desde la última puesta a cero.
        pub contador: u32,
        /// Lo escrito en el campo de texto.
        pub nombre: String,
    }

    impl AppDeEjemplo {
        /// Dibuja la aplicación dentro de su ventana.
        pub fn dibujar(&mut self, ui: &mut egui::Ui) {
            if ui.add(egui::Button::new(ROTULO_DE_SUMAR)).clicked() {
                self.contador += 1;
            }
            ui.add(egui::Label::new(format!("Contador: {}", self.contador)));
            ui.add(egui::TextEdit::singleline(&mut self.nombre));
        }
    }
}

/// El módulo de integración: el único que crea la sesión de inspección y llama al bucle.
mod inspeccion {
    use super::aplicacion::AppDeEjemplo;
    use inspeccion_egui::{
        bucle, AplicacionInspeccionable, CarpetaConfinada, CodigoDeFallo, Fallo, Sesion,
        UltimoFotograma,
    };
    use serde_json::{json, Value};

    /// Argumento que pide el modo de inspección.
    pub const ARGUMENTO_DE_INSPECCION: &str = "--inspeccion";

    /// Argumento que precede a la carpeta autorizada para escribir.
    pub const ARGUMENTO_DE_LA_CARPETA: &str = "--carpeta";

    /// Tamaño de la pantalla simulada al empezar, en puntos: el de la ventana de la aplicación.
    pub const TAMANO_DE_LA_PANTALLA: egui::Vec2 = egui::vec2(800.0, 600.0);

    /// Acción propia de la aplicación de ejemplo: pone el contador a cero.
    pub const ACCION_PONER_A_CERO: &str = "poner_a_cero";

    /// Código de salida de una sesión terminada con normalidad.
    const SALIDA_CORRECTA: i32 = 0;

    /// Código de salida cuando falla la lectura de la entrada o la escritura de la salida.
    const SALIDA_FALLO_DE_ENTRADA_O_SALIDA: i32 = 1;

    /// Código de salida cuando los argumentos o la carpeta no valen.
    const SALIDA_ARGUMENTOS_NO_VALIDOS: i32 = 2;

    /// Si los argumentos del proceso piden la inspección.
    pub fn pedida(argumentos: &[String]) -> bool {
        argumentos
            .iter()
            .any(|argumento| argumento == ARGUMENTO_DE_INSPECCION)
    }

    /// La carpeta autorizada que dicen los argumentos.
    ///
    /// # Errores
    /// `argumentos_no_validos` si falta la carpeta; los de [`CarpetaConfinada::nueva`] si no
    /// existe o no es una carpeta.
    pub fn carpeta_de(argumentos: &[String]) -> Result<CarpetaConfinada, Fallo> {
        let valor = argumentos
            .iter()
            .position(|argumento| argumento == ARGUMENTO_DE_LA_CARPETA)
            .and_then(|posicion| argumentos.get(posicion + 1))
            .ok_or_else(|| {
                Fallo::nuevo(CodigoDeFallo::ArgumentosNoValidos, "falta --carpeta <ruta>")
            })?;
        CarpetaConfinada::nueva(std::path::Path::new(valor))
    }

    /// La aplicación de ejemplo vista por la inspección.
    pub struct Adaptador {
        /// La aplicación, sin cambios.
        app: AppDeEjemplo,
    }

    impl Adaptador {
        /// La aplicación inspeccionada, para las pruebas.
        #[cfg(test)]
        pub fn app(&self) -> &AppDeEjemplo {
            &self.app
        }
    }

    impl AplicacionInspeccionable for Adaptador {
        fn fotograma(&mut self, ui: &mut egui::Ui) {
            egui::CentralPanel::default().show(ui, |ui| self.app.dibujar(ui));
        }

        fn estado_propio(&self, _ultimo: &UltimoFotograma) -> Value {
            json!({ "contador": self.app.contador, "nombre": self.app.nombre })
        }

        fn accion_propia(&mut self, nombre: &str, _datos: &Value) -> Option<Result<Value, Fallo>> {
            match nombre {
                ACCION_PONER_A_CERO => {
                    self.app.contador = 0;
                    Some(Ok(json!({ "contador": 0 })))
                }
                _ => None,
            }
        }

        fn trabajos_pendientes(&self) -> bool {
            false
        }
    }

    /// Una sesión de inspección sobre la aplicación, con su carpeta autorizada.
    pub fn sesion(app: AppDeEjemplo, carpeta: CarpetaConfinada) -> Sesion<Adaptador> {
        Sesion::nueva(
            egui::Context::default(),
            Adaptador { app },
            TAMANO_DE_LA_PANTALLA,
            Some(carpeta),
        )
    }

    /// Atiende el protocolo por la entrada y la salida estándar hasta el final.
    ///
    /// # Devuelve
    /// El código de salida del proceso. Un fallo de arranque se describe en JSON por la salida de
    /// errores.
    pub fn ejecutar(argumentos: &[String]) -> i32 {
        let carpeta = match carpeta_de(argumentos) {
            Ok(carpeta) => carpeta,
            Err(fallo) => {
                eprintln!("{}", fallo.a_json());
                return SALIDA_ARGUMENTOS_NO_VALIDOS;
            }
        };
        let mut sesion = sesion(AppDeEjemplo::default(), carpeta);
        let entrada = std::io::stdin().lock();
        let salida = std::io::stdout().lock();
        match bucle::atender(entrada, salida, &mut sesion) {
            Ok(()) => SALIDA_CORRECTA,
            Err(error) => {
                eprintln!("fallo de entrada o salida en la inspección: {error}");
                SALIDA_FALLO_DE_ENTRADA_O_SALIDA
            }
        }
    }
}

fn main() {
    let argumentos: Vec<String> = std::env::args().collect();
    if inspeccion::pedida(&argumentos) {
        std::process::exit(inspeccion::ejecutar(&argumentos));
    }
    println!(
        "Lánzalo con {} {} <ruta> y escribe peticiones JSON, una por línea.",
        inspeccion::ARGUMENTO_DE_INSPECCION,
        inspeccion::ARGUMENTO_DE_LA_CARPETA
    );
}

/// Las pruebas mínimas que todo programa hace con su integración, numeradas como en la norma.
/// Hablan con la aplicación por el protocolo, en memoria, dentro de carpetas temporales propias.
#[cfg(test)]
mod pruebas {
    use super::aplicacion::{AppDeEjemplo, ROTULO_DE_SUMAR};
    use super::inspeccion::{self, Adaptador, ACCION_PONER_A_CERO};
    use inspeccion_egui::{bucle, Sesion};
    use serde_json::{json, Value};

    /// Lo más que ocupa la respuesta a salir: una línea corta, sin el estado.
    const TOPE_DE_LA_RESPUESTA_A_SALIR: usize = 512;

    /// Carpeta temporal propia de una prueba, retirada al terminar.
    struct Carpeta(std::path::PathBuf);

    impl Carpeta {
        fn nueva() -> Self {
            static SIGUIENTE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let numero = SIGUIENTE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let instante = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|desde| desde.as_nanos())
                .unwrap_or_default();
            let ruta = std::env::temp_dir().join(format!(
                "referencia_inspeccion_{}_{numero}_{instante}",
                std::process::id()
            ));
            std::fs::create_dir_all(&ruta).expect("crear la carpeta de prueba");
            Self(ruta)
        }

        fn argumentos(&self) -> Vec<String> {
            vec![
                "programa".to_string(),
                inspeccion::ARGUMENTO_DE_INSPECCION.to_string(),
                inspeccion::ARGUMENTO_DE_LA_CARPETA.to_string(),
                self.0.display().to_string(),
            ]
        }
    }

    impl Drop for Carpeta {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Una sesión como la que monta el módulo de integración con los argumentos de la carpeta.
    fn sesion_en(carpeta: &Carpeta) -> Sesion<Adaptador> {
        let autorizada = inspeccion::carpeta_de(&carpeta.argumentos()).expect("carpeta válida");
        inspeccion::sesion(AppDeEjemplo::default(), autorizada)
    }

    /// Manda las peticiones por el bucle, como lo haría un proceso, y devuelve las respuestas.
    fn conversar(sesion: &mut Sesion<Adaptador>, peticiones: &[Value]) -> Vec<Value> {
        let entrada: String = peticiones
            .iter()
            .map(|peticion| format!("{peticion}\n"))
            .collect();
        let mut salida = Vec::new();
        bucle::atender(entrada.as_bytes(), &mut salida, sesion).expect("bucle");
        String::from_utf8(salida)
            .expect("salida UTF-8")
            .lines()
            .map(|linea| serde_json::from_str(linea).expect("respuesta JSON"))
            .collect()
    }

    /// El código de fallo de una respuesta.
    fn codigo(respuesta: &Value) -> &str {
        respuesta["error"]["codigo"]
            .as_str()
            .unwrap_or("sin código")
    }

    /// Caso 1: los argumentos piden la inspección y exigen la carpeta autorizada.
    #[test]
    fn n1_los_argumentos_piden_la_inspeccion_y_exigen_la_carpeta() {
        let carpeta = Carpeta::nueva();
        assert!(inspeccion::pedida(&carpeta.argumentos()));
        assert!(!inspeccion::pedida(&["programa".to_string()]));
        let sin_carpeta = [
            "programa".to_string(),
            inspeccion::ARGUMENTO_DE_INSPECCION.to_string(),
        ];
        let fallo = inspeccion::carpeta_de(&sin_carpeta).expect_err("sin carpeta");
        assert_eq!(fallo.a_json()["codigo"], "argumentos_no_validos");
        let autorizada = inspeccion::carpeta_de(&carpeta.argumentos()).expect("con carpeta");
        assert_eq!(
            autorizada.raiz().canonicalize().expect("raíz"),
            carpeta.0.canonicalize().expect("carpeta")
        );
    }

    /// Caso 2: el estado describe los controles de la aplicación y lo que solo ella sabe.
    #[test]
    fn n2_el_estado_describe_la_aplicacion() {
        let carpeta = Carpeta::nueva();
        let mut sesion = sesion_en(&carpeta);
        let respuestas = conversar(&mut sesion, &[json!({"accion":"estado"})]);
        let estado = &respuestas[0]["estado"];
        let nodos = estado["accesibilidad"]["nodos"].as_array().expect("nodos");
        assert!(
            nodos.iter().any(|nodo| nodo["etiqueta"] == ROTULO_DE_SUMAR),
            "falta el botón: {estado}"
        );
        assert_eq!(estado["aplicacion"]["contador"], 0);
    }

    /// Caso 3: un clic por etiqueta pulsa el botón y la aplicación lo nota.
    #[test]
    fn n3_un_clic_por_etiqueta_cambia_la_aplicacion() {
        let carpeta = Carpeta::nueva();
        let mut sesion = sesion_en(&carpeta);
        let respuestas = conversar(
            &mut sesion,
            &[json!({"accion":"clic","etiqueta":ROTULO_DE_SUMAR})],
        );
        assert_eq!(respuestas[0]["ok"], true, "{}", respuestas[0]);
        assert_eq!(respuestas[0]["estado"]["aplicacion"]["contador"], 1);
        assert_eq!(sesion.app().app().contador, 1);
    }

    /// Caso 4: tras pulsar el campo de texto, lo escrito llega a la aplicación.
    #[test]
    fn n4_escribir_en_el_campo_lo_rellena() {
        let carpeta = Carpeta::nueva();
        let mut sesion = sesion_en(&carpeta);
        let estado = &conversar(&mut sesion, &[json!({"accion":"estado"})])[0]["estado"];
        let campo = estado["accesibilidad"]["nodos"]
            .as_array()
            .expect("nodos")
            .iter()
            .find(|nodo| nodo["rol"] == "TextInput")
            .expect("el campo de texto");
        let centro = &campo["rect"]["centro"];
        let respuestas = conversar(
            &mut sesion,
            &[
                json!({"accion":"clic","x":centro["x"],"y":centro["y"]}),
                json!({"accion":"escribir","texto":"Ada"}),
            ],
        );
        assert_eq!(respuestas[1]["ok"], true, "{}", respuestas[1]);
        assert_eq!(respuestas[1]["estado"]["aplicacion"]["nombre"], "Ada");
    }

    /// Caso 5: la captura se escribe dentro de la carpeta autorizada, y una ruta que sale de ella se
    /// rechaza sin escribir nada.
    #[test]
    fn n5_la_captura_queda_dentro_de_la_carpeta() {
        let carpeta = Carpeta::nueva();
        let mut sesion = sesion_en(&carpeta);
        let respuestas = conversar(
            &mut sesion,
            &[
                json!({"accion":"captura","archivo":"pantalla.png"}),
                json!({"accion":"captura","archivo":"../fuera.png"}),
            ],
        );
        assert_eq!(respuestas[0]["ok"], true, "{}", respuestas[0]);
        assert!(carpeta.0.join("pantalla.png").is_file());
        assert_eq!(codigo(&respuestas[1]), "ruta_no_permitida");
        let fuera = carpeta.0.parent().expect("padre").join("fuera.png");
        assert!(!fuera.exists(), "se escribió {}", fuera.display());
    }

    /// Caso 6: una acción propia llega a la aplicación; una que nadie conoce recibe su fallo.
    #[test]
    fn n6_las_acciones_propias_llegan_a_la_aplicacion() {
        let carpeta = Carpeta::nueva();
        let mut sesion = sesion_en(&carpeta);
        let respuestas = conversar(
            &mut sesion,
            &[
                json!({"accion":"clic","etiqueta":ROTULO_DE_SUMAR}),
                json!({"accion":ACCION_PONER_A_CERO}),
                json!({"accion":"no_existe"}),
            ],
        );
        assert_eq!(respuestas[1]["ok"], true, "{}", respuestas[1]);
        assert_eq!(respuestas[1]["estado"]["aplicacion"]["contador"], 0);
        assert_eq!(codigo(&respuestas[2]), "accion_desconocida");
    }

    /// Caso 7: salir responde con una línea corta, sin el estado, y cierra el bucle: lo que venga
    /// después no se atiende.
    #[test]
    fn n7_salir_responde_corto_y_cierra_el_bucle() {
        let carpeta = Carpeta::nueva();
        let mut sesion = sesion_en(&carpeta);
        let respuestas = conversar(
            &mut sesion,
            &[json!({"accion":"salir"}), json!({"accion":"estado"})],
        );
        assert_eq!(respuestas.len(), 1, "{respuestas:?}");
        assert_eq!(respuestas[0]["ok"], true);
        assert!(respuestas[0].get("estado").is_none());
        assert!(respuestas[0].to_string().len() <= TOPE_DE_LA_RESPUESTA_A_SALIR);
        assert!(sesion.terminada());
    }
}
