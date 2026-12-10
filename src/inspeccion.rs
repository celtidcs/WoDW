//! Integración de `inspeccion-egui` para inspeccionar la interfaz de WoDW sin
//! ventana, sin GPU, sin red ni proceso Worker externo.
//!
//! Es el único módulo del proyecto que importa `inspeccion_egui` (norma N3).
//! Arranca cuando se invoca el binario con `--inspeccion --carpeta <ruta>` y
//! atiende peticiones JSON por la entrada y la salida estándar.

use crate::configuracion::{ConfiguracionInterfaz, ConfiguracionWodw};
use crate::seguridad::AccesoPortapapeles;
use crate::ui::{fuentes, textos, VentanaPrincipal};
use inspeccion_egui::{
    bucle, AplicacionInspeccionable, CarpetaConfinada, CodigoDeFallo, Fallo, Sesion,
    UltimoFotograma,
};
use serde_json::{json, Value};
use std::path::Path;
use std::process::ExitCode;

/// Argumento que activa el modo de inspección sin ventana.
pub const ARGUMENTO_DE_INSPECCION: &str = "--inspeccion";

/// Argumento que precede a la carpeta autorizada para capturas y archivos.
pub const ARGUMENTO_DE_LA_CARPETA: &str = "--carpeta";

/// Acción propia que abre o cierra el panel de accesos directos.
pub const ACCION_ALTERNAR_ACCESOS: &str = "alternar_accesos";

/// Nombre del archivo de registro dentro de la carpeta confinada (N5.3).
const ARCHIVO_REGISTRO_INSPECCION: &str = "wodw-registro-inspeccion.txt";

/// Código de salida de una sesión terminada con normalidad (N4.2).
const SALIDA_CORRECTA: u8 = 0;

/// Código de salida cuando falla leer la entrada o escribir la salida (N4.2).
const SALIDA_FALLO_DE_ENTRADA_O_SALIDA: u8 = 1;

/// Código de salida cuando los argumentos o la carpeta no son válidos (N4.2).
const SALIDA_ARGUMENTOS_NO_VALIDOS: u8 = 2;

/// Indica si los argumentos de la línea de órdenes piden el modo de inspección.
#[must_use]
pub fn pedida(argumentos: &[String]) -> bool {
    argumentos
        .iter()
        .any(|argumento| argumento == ARGUMENTO_DE_INSPECCION)
}

/// Resuelve la carpeta confinada indicada tras `--carpeta <ruta>`.
///
/// # Errors
/// Devuelve [`CodigoDeFallo::ArgumentosNoValidos`] si falta `--carpeta <ruta>`,
/// o el fallo devuelto por [`CarpetaConfinada::nueva`] si la ruta no existe o
/// no es un directorio.
pub fn carpeta_de(argumentos: &[String]) -> Result<CarpetaConfinada, Fallo> {
    let valor = argumentos
        .iter()
        .position(|argumento| argumento == ARGUMENTO_DE_LA_CARPETA)
        .and_then(|posicion| argumentos.get(posicion + 1))
        .ok_or_else(|| {
            Fallo::nuevo(CodigoDeFallo::ArgumentosNoValidos, "falta --carpeta <ruta>")
        })?;
    CarpetaConfinada::nueva(Path::new(valor))
}

/// Tamaño inicial de la pantalla simulada, tomado de [`ConfiguracionInterfaz::default`] (N4.4).
fn tamano_inicial() -> egui::Vec2 {
    let interfaz = ConfiguracionInterfaz::default();
    egui::vec2(interfaz.ancho_inicial, interfaz.alto_inicial)
}

/// Portapapeles inerte para la inspección: nunca accede al sistema operativo.
struct PortapapelesInerte;

impl AccesoPortapapeles for PortapapelesInerte {
    fn leer_texto(&self) -> Option<String> {
        None
    }

    fn vaciar(&self) -> bool {
        false
    }

    fn disponible(&self) -> bool {
        false
    }
}

/// Configuración segura e inerte para inspección local dentro de `carpeta`.
fn configuracion_inspeccion(carpeta: &CarpetaConfinada) -> ConfiguracionWodw {
    let mut cfg = ConfiguracionWodw::default();
    // El botón del pánico purga la sesión sin abortar el proceso de inspección.
    cfg.panico.abortar_proceso = false;
    // Cualquier guardado del registro queda confinado dentro de la carpeta autorizada (N5.3).
    cfg.registro.ruta_automatica = Some(carpeta.raiz().join(ARCHIVO_REGISTRO_INSPECCION));
    cfg.canarios.habilitados = false;
    cfg.actualizaciones.comprobar_al_iniciar = false;
    cfg.automatizacion.minutos_inactividad_purga = 0;
    cfg
}

/// Adaptador que expone [`VentanaPrincipal`] al protocolo de `inspeccion-egui`.
pub struct AdaptadorWodw {
    ventana: VentanaPrincipal,
}

impl AdaptadorWodw {
    /// Construye el adaptador con una ventana real sin sesión de red ni Worker externo.
    #[must_use]
    pub fn nuevo(carpeta: &CarpetaConfinada) -> Self {
        let cfg = configuracion_inspeccion(carpeta);
        let ventana = VentanaPrincipal::nueva_con_portapapeles(
            cfg,
            None,
            Box::new(|| {}),
            Box::new(PortapapelesInerte),
        );
        Self { ventana }
    }

    /// Acceso de solo lectura a la ventana inspeccionada, para pruebas.
    #[cfg(test)]
    pub fn ventana(&self) -> &VentanaPrincipal {
        &self.ventana
    }
}

impl AplicacionInspeccionable for AdaptadorWodw {
    fn fotograma(&mut self, ui: &mut egui::Ui) {
        self.ventana.dibujar(ui);
    }

    fn estado_propio(&self, _ultimo: &UltimoFotograma) -> Value {
        let estado = self.ventana.estado();
        let activa = estado.pestana_activa();
        json!({
            "pestanas": estado.pestanas().len(),
            "pestana_activa": estado.indice_activo(),
            "barra": estado.barra(),
            "url_activa": activa.url(),
            "titulo_activo": activa.titulo(),
            "accesos_abiertos": self.ventana.accesos_abiertos(),
            "mensaje_estado": self.ventana.mensaje_estado(),
            "entradas_registro": self.ventana.registro().entradas().count(),
        })
    }

    fn accion_propia(&mut self, nombre: &str, _datos: &Value) -> Option<Result<Value, Fallo>> {
        match nombre {
            ACCION_ALTERNAR_ACCESOS => {
                self.ventana.alternar_accesos();
                Some(Ok(json!({
                    "accesos_abiertos": self.ventana.accesos_abiertos(),
                })))
            }
            _ => None,
        }
    }

    fn trabajos_pendientes(&self) -> bool {
        false
    }

    fn titulo_de_la_ventana(&self) -> Option<String> {
        Some(textos::titulo_ventana())
    }
}

/// Crea una sesión de inspección lista para atender peticiones sobre [`AdaptadorWodw`].
#[must_use]
pub fn sesion(carpeta: CarpetaConfinada) -> Sesion<AdaptadorWodw> {
    let adaptador = AdaptadorWodw::nuevo(&carpeta);
    let ctx = egui::Context::default();
    fuentes::instalar(&ctx);
    Sesion::nueva(ctx, adaptador, tamano_inicial(), Some(carpeta))
}

/// Ejecuta el modo de inspección atendiendo peticiones JSON por `stdin`/`stdout`.
///
/// Devuelve `0` si termina con normalidad, `1` ante un error de entrada/salida y
/// `2` si los argumentos o la carpeta no son válidos (escribiendo el fallo en
/// JSON por `stderr`).
#[must_use]
pub fn ejecutar(argumentos: &[String]) -> ExitCode {
    let carpeta = match carpeta_de(argumentos) {
        Ok(carpeta) => carpeta,
        Err(fallo) => {
            eprintln!("{}", fallo.a_json());
            return ExitCode::from(SALIDA_ARGUMENTOS_NO_VALIDOS);
        }
    };
    let mut sesion = sesion(carpeta);
    let entrada = std::io::stdin().lock();
    let salida = std::io::stdout().lock();
    match bucle::atender(entrada, salida, &mut sesion) {
        Ok(()) => ExitCode::from(SALIDA_CORRECTA),
        Err(error) => {
            eprintln!("fallo de entrada o salida en la inspección: {error}");
            ExitCode::from(SALIDA_FALLO_DE_ENTRADA_O_SALIDA)
        }
    }
}

/// Pruebas mínimas N10 sobre el adaptador real de WoDW, en memoria y sin red ni GPU.
#[cfg(test)]
mod pruebas {
    use super::{
        AdaptadorWodw, ACCION_ALTERNAR_ACCESOS, ARGUMENTO_DE_INSPECCION, ARGUMENTO_DE_LA_CARPETA,
    };
    use crate::ui::textos;
    use inspeccion_egui::{bucle, Sesion};
    use serde_json::{json, Value};

    /// Tope de longitud de la respuesta corta a `salir` (sin incluir el estado).
    const TOPE_DE_LA_RESPUESTA_A_SALIR: usize = 512;

    /// Carpeta temporal propia de una prueba, eliminada al soltarse.
    struct CarpetaTemporal(std::path::PathBuf);

    impl CarpetaTemporal {
        fn nueva() -> Self {
            static SIGUIENTE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let numero = SIGUIENTE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let instante = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|desde| desde.as_nanos())
                .unwrap_or_default();
            let ruta = std::env::temp_dir().join(format!(
                "wodw_inspeccion_{}_{numero}_{instante}",
                std::process::id()
            ));
            std::fs::create_dir_all(&ruta).expect("crear carpeta temporal de inspección");
            Self(ruta)
        }

        fn argumentos(&self) -> Vec<String> {
            vec![
                "wodw".to_string(),
                ARGUMENTO_DE_INSPECCION.to_string(),
                ARGUMENTO_DE_LA_CARPETA.to_string(),
                self.0.display().to_string(),
            ]
        }
    }

    impl Drop for CarpetaTemporal {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sesion_en(carpeta: &CarpetaTemporal) -> Sesion<AdaptadorWodw> {
        let autorizada = super::carpeta_de(&carpeta.argumentos()).expect("carpeta válida");
        super::sesion(autorizada)
    }

    fn conversar(sesion: &mut Sesion<AdaptadorWodw>, peticiones: &[Value]) -> Vec<Value> {
        let entrada: String = peticiones
            .iter()
            .map(|peticion| format!("{peticion}\n"))
            .collect();
        let mut salida = Vec::new();
        bucle::atender(entrada.as_bytes(), &mut salida, sesion).expect("bucle de inspección");
        String::from_utf8(salida)
            .expect("salida UTF-8")
            .lines()
            .map(|linea| serde_json::from_str(linea).expect("respuesta JSON"))
            .collect()
    }

    fn codigo(respuesta: &Value) -> &str {
        respuesta["error"]["codigo"]
            .as_str()
            .unwrap_or("sin código")
    }

    /// Caso N10.1: los argumentos piden la inspección y exigen la carpeta autorizada.
    #[test]
    fn n1_los_argumentos_piden_la_inspeccion_y_exigen_la_carpeta() {
        let carpeta = CarpetaTemporal::nueva();
        assert!(super::pedida(&carpeta.argumentos()));
        assert!(!super::pedida(&["wodw".to_string()]));

        let sin_carpeta = ["wodw".to_string(), ARGUMENTO_DE_INSPECCION.to_string()];
        let fallo = super::carpeta_de(&sin_carpeta).expect_err("debe fallar sin carpeta");
        assert_eq!(fallo.a_json()["codigo"], "argumentos_no_validos");

        let autorizada = super::carpeta_de(&carpeta.argumentos()).expect("con carpeta");
        assert_eq!(
            autorizada.raiz().canonicalize().expect("raíz"),
            carpeta.0.canonicalize().expect("carpeta")
        );
    }

    /// Caso N10.2: el estado describe controles conocidos de WoDW y su estado propio.
    #[test]
    fn n2_el_estado_describe_la_aplicacion() {
        let carpeta = CarpetaTemporal::nueva();
        let mut sesion = sesion_en(&carpeta);
        let respuestas = conversar(&mut sesion, &[json!({"accion": "estado"})]);
        let estado = &respuestas[0]["estado"];
        let nodos = estado["accesibilidad"]["nodos"].as_array().expect("nodos");
        assert!(
            nodos
                .iter()
                .any(|nodo| nodo["etiqueta"] == textos::BOTON_NUEVA_PESTANA),
            "falta el botón de nueva pestaña: {estado}"
        );
        assert_eq!(estado["aplicacion"]["pestanas"], 1);
        assert_eq!(estado["aplicacion"]["pestana_activa"], 0);
        assert_eq!(estado["aplicacion"]["accesos_abiertos"], false);
    }

    /// Caso N10.3: un clic por etiqueta pulsa un control y la aplicación lo nota.
    #[test]
    fn n3_un_clic_por_etiqueta_cambia_la_aplicacion() {
        let carpeta = CarpetaTemporal::nueva();
        let mut sesion = sesion_en(&carpeta);
        let respuestas = conversar(
            &mut sesion,
            &[json!({"accion": "clic", "etiqueta": textos::BOTON_NUEVA_PESTANA})],
        );
        assert_eq!(respuestas[0]["ok"], true, "{}", respuestas[0]);
        assert_eq!(respuestas[0]["estado"]["aplicacion"]["pestanas"], 2);
        assert_eq!(sesion.app().ventana().estado().pestanas().len(), 2);
    }

    /// Caso N10.4: tras pulsar la barra de direcciones, lo escrito llega a la aplicación.
    #[test]
    fn n4_escribir_en_el_campo_lo_rellena() {
        let carpeta = CarpetaTemporal::nueva();
        let mut sesion = sesion_en(&carpeta);
        let estado = &conversar(&mut sesion, &[json!({"accion": "estado"})])[0]["estado"];
        let campo = estado["accesibilidad"]["nodos"]
            .as_array()
            .expect("nodos")
            .iter()
            .find(|nodo| nodo["rol"] == "TextInput")
            .expect("barra de direcciones");
        let centro = &campo["rect"]["centro"];
        let respuestas = conversar(
            &mut sesion,
            &[
                json!({"accion": "clic", "x": centro["x"], "y": centro["y"]}),
                json!({"accion": "escribir", "texto": "ejemplo.onion"}),
            ],
        );
        assert_eq!(respuestas[1]["ok"], true, "{}", respuestas[1]);
        assert_eq!(
            respuestas[1]["estado"]["aplicacion"]["barra"],
            "ejemplo.onion"
        );
    }

    /// Caso N10.5: la captura queda dentro de la carpeta y una ruta con `..` se rechaza.
    #[test]
    fn n5_la_captura_queda_dentro_de_la_carpeta() {
        let carpeta = CarpetaTemporal::nueva();
        let mut sesion = sesion_en(&carpeta);
        let respuestas = conversar(
            &mut sesion,
            &[
                json!({"accion": "captura", "archivo": "pantalla.png"}),
                json!({"accion": "captura", "archivo": "../fuera.png"}),
            ],
        );
        assert_eq!(respuestas[0]["ok"], true, "{}", respuestas[0]);
        assert!(carpeta.0.join("pantalla.png").is_file());
        assert_eq!(codigo(&respuestas[1]), "ruta_no_permitida");
        let fuera = carpeta.0.parent().expect("padre").join("fuera.png");
        assert!(!fuera.exists(), "se escribió fuera: {}", fuera.display());
    }

    /// Caso N10.6: una acción propia llega a WoDW y una desconocida devuelve `accion_desconocida`.
    #[test]
    fn n6_las_acciones_propias_llegan_a_la_aplicacion() {
        let carpeta = CarpetaTemporal::nueva();
        let mut sesion = sesion_en(&carpeta);
        let respuestas = conversar(
            &mut sesion,
            &[
                json!({"accion": ACCION_ALTERNAR_ACCESOS}),
                json!({"accion": "no_existe"}),
            ],
        );
        assert_eq!(respuestas[0]["ok"], true, "{}", respuestas[0]);
        assert_eq!(
            respuestas[0]["estado"]["aplicacion"]["accesos_abiertos"],
            true
        );
        assert_eq!(codigo(&respuestas[1]), "accion_desconocida");
    }

    /// Caso N10.7: `salir` responde corto, sin estado, y cierra el bucle.
    #[test]
    fn n7_salir_responde_corto_y_cierra_el_bucle() {
        let carpeta = CarpetaTemporal::nueva();
        let mut sesion = sesion_en(&carpeta);
        let respuestas = conversar(
            &mut sesion,
            &[json!({"accion": "salir"}), json!({"accion": "estado"})],
        );
        assert_eq!(respuestas.len(), 1, "{respuestas:?}");
        assert_eq!(respuestas[0]["ok"], true);
        assert!(respuestas[0].get("estado").is_none());
        assert!(respuestas[0].to_string().len() <= TOPE_DE_LA_RESPUESTA_A_SALIR);
        assert!(sesion.terminada());
    }
}
