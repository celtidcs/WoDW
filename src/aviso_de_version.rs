//! Integración de `aviso-version-github` en WoDW (módulo único, N3).
//!
//! Este es el **único módulo** del programa que importa `aviso_version_github`.
//!
//! # Desviaciones documentadas respecto a la plantilla de referencia
//!
//! - **Anonimato obligatorio (N5):** WoDW nunca abre conexiones HTTPS directas ni
//!   usa `ConsultaHttps` ni `proxy_del_sistema`. Toda petición sale 100 % por
//!   Tor/Arti mediante [`ConsultaTor`] con el aislamiento dedicado
//!   [`AISLAMIENTO_VERSIONES`], que no comparte circuito con ninguna pestaña.
//! - **Compatibilidad de configuración (N4):** [`PreferenciasDeVersion::desde_configuracion`]
//!   construye [`AjustesDeVersionNueva`] a partir de la sección existente
//!   `[actualizaciones]` ([`ConfiguracionActualizaciones`]) para no romper los
//!   archivos `wodw.toml` existentes ni `wodw.ejemplo.toml`.

use crate::configuracion::ConfiguracionActualizaciones;
use crate::maestro::red::{ClienteTor, RespuestaHttp};
use aviso_version_github::{
    comprobar, decidir_aviso, interpretar_respuesta, AjustesDeVersionNueva, AvisoDeVersionNueva,
    ConsultaDeVersion, FalloDeComprobacion, OrigenDeLasVersiones, LIMITE_DE_RESPUESTA_POR_DEFECTO,
    SEGUNDOS_DE_ESPERA_POR_DEFECTO,
};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::{mpsc, Arc};
use std::thread;

/// Nombre con que el programa se identifica ante `aviso-version-github`.
pub const NOMBRE_DEL_PROGRAMA: &str = "wodw";

/// Repositorio `dueño/nombre` donde WoDW publica sus versiones.
pub const REPOSITORIO_DE_VERSIONES_POR_DEFECTO: &str = "celtidcs/WoDW";

/// Nombre del hilo de trabajo de la comprobación de versión (N6).
const NOMBRE_DEL_HILO: &str = "aviso-de-version";

/// Aislamiento propio de la consulta de versiones: no comparte circuito con
/// ninguna pestaña (los identificadores de pestaña empiezan en 1).
pub const AISLAMIENTO_VERSIONES: u64 = u64::MAX;

/// Código HTTP esperado para una respuesta válida de la API de GitHub.
const ESTADO_HTTP_OK: u16 = 200;

/// Sufijo de la operación `Get the latest release` en la URL de la API.
const SUFIJO_API_RELEASES_LATEST: &str = "/releases/latest";

/// Segmento que precede a `dueño/nombre` en la URL de la API de GitHub.
const SEGMENTO_API_REPOS: &str = "/repos/";

/// Sufijo de la ruta de etiquetas en la URL web de publicaciones.
const SUFIJO_WEB_RELEASES_TAG: &str = "/releases/tag";

/// Preferencias del aviso de versión nueva en el formato de la integración.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreferenciasDeVersion {
    /// Si se comprueba al arrancar si hay versión nueva.
    #[serde(default = "activada_por_defecto")]
    pub comprobar_version_nueva: bool,
    /// Repositorio, servidor y límites validados por `aviso-version-github`.
    #[serde(default = "ajustes_de_fabrica")]
    pub ajustes_de_version: AjustesDeVersionNueva,
}

impl Default for PreferenciasDeVersion {
    /// Comprobación activada con los ajustes de fábrica.
    fn default() -> Self {
        Self {
            comprobar_version_nueva: activada_por_defecto(),
            ajustes_de_version: ajustes_de_fabrica(),
        }
    }
}

impl PreferenciasDeVersion {
    /// Construye las preferencias a partir de la sección `[actualizaciones]` de `wodw.toml`.
    pub fn desde_configuracion(cfg: &ConfiguracionActualizaciones) -> Self {
        Self {
            comprobar_version_nueva: cfg.comprobar_al_iniciar,
            ajustes_de_version: ajustes_desde_configuracion(cfg),
        }
    }
}

/// La comprobación viene activada de fábrica.
fn activada_por_defecto() -> bool {
    true
}

/// Ajustes de fábrica: el repositorio de WoDW en `github.com` y los límites de la biblioteca.
pub fn ajustes_de_fabrica() -> AjustesDeVersionNueva {
    AjustesDeVersionNueva::para_repositorio(REPOSITORIO_DE_VERSIONES_POR_DEFECTO)
}

/// Traduce [`ConfiguracionActualizaciones`] a [`AjustesDeVersionNueva`].
///
/// Si `url_api` o `url_publicaciones` no siguen el formato de GitHub esperado,
/// devuelve ajustes que [`OrigenDeLasVersiones::desde_ajustes`] rechazará como
/// [`FalloDeComprobacion::AjustesNoValidos`] en lugar de fabricar una URL arbitraria.
pub fn ajustes_desde_configuracion(cfg: &ConfiguracionActualizaciones) -> AjustesDeVersionNueva {
    let api_limpia = cfg.url_api.trim_end_matches('/');
    let Some((url_api, repositorio)) = api_limpia
        .strip_suffix(SUFIJO_API_RELEASES_LATEST)
        .and_then(|base| base.rsplit_once(SEGMENTO_API_REPOS))
    else {
        return AjustesDeVersionNueva {
            repositorio: String::new(),
            url_api: cfg.url_api.clone(),
            url_web: cfg.url_publicaciones.clone(),
            segundos_de_espera: SEGUNDOS_DE_ESPERA_POR_DEFECTO,
            limite_de_respuesta_en_bytes: LIMITE_DE_RESPUESTA_POR_DEFECTO,
        };
    };

    let sufijo_repo = format!("/{repositorio}");
    let url_web = cfg
        .url_publicaciones
        .trim_end_matches('/')
        .strip_suffix(SUFIJO_WEB_RELEASES_TAG)
        .and_then(|base| base.strip_suffix(&sufijo_repo))
        .unwrap_or_default()
        .to_string();

    AjustesDeVersionNueva {
        repositorio: repositorio.to_string(),
        url_api: url_api.to_string(),
        url_web,
        segundos_de_espera: SEGUNDOS_DE_ESPERA_POR_DEFECTO,
        limite_de_respuesta_en_bytes: LIMITE_DE_RESPUESTA_POR_DEFECTO,
    }
}

/// Dónde deja el programa los fallos de la comprobación (nunca se muestran como error al usuario).
pub type Registro = Arc<dyn Fn(&dyn fmt::Display) + Send + Sync>;

/// Resultado que llega por el canal al terminar la comprobación.
pub type ResultadoDeVersion = Option<AvisoDeVersionNueva>;

/// Consulta de versión ejecutada 100 % por Tor/Arti con circuito aislado (N5).
pub struct ConsultaTor {
    cliente: Arc<ClienteTor>,
    runtime: tokio::runtime::Handle,
    limite_de_respuesta_en_bytes: u64,
}

impl ConsultaTor {
    /// Prepara una consulta sobre `cliente` ejecutada en `runtime` con un tope de respuesta.
    pub fn nueva(
        cliente: Arc<ClienteTor>,
        runtime: tokio::runtime::Handle,
        limite_de_respuesta_en_bytes: u64,
    ) -> Self {
        Self {
            cliente,
            runtime,
            limite_de_respuesta_en_bytes,
        }
    }
}

impl ConsultaDeVersion for ConsultaTor {
    /// Pide `url` por Tor con [`AISLAMIENTO_VERSIONES`] y valida estado 200, límite y UTF-8.
    fn pedir(&self, url: &str) -> Result<String, FalloDeComprobacion> {
        let url_parseada = url::Url::parse(url)
            .map_err(|e| FalloDeComprobacion::Red(format!("dirección inválida: {e}")))?;
        if url_parseada.scheme() != "https" {
            return Err(FalloDeComprobacion::Red(
                "solo se permiten direcciones https".to_string(),
            ));
        }
        let respuesta = self
            .runtime
            .block_on(self.cliente.obtener(AISLAMIENTO_VERSIONES, &url_parseada))
            .map_err(|e| FalloDeComprobacion::Red(e.to_string()))?;
        validar_respuesta_http(respuesta, self.limite_de_respuesta_en_bytes)
    }
}

/// Valida estado HTTP 200, tamaño máximo del cuerpo y codificación UTF-8.
fn validar_respuesta_http(
    respuesta: RespuestaHttp,
    limite_de_respuesta_en_bytes: u64,
) -> Result<String, FalloDeComprobacion> {
    if respuesta.codigo_estado() != ESTADO_HTTP_OK {
        return Err(FalloDeComprobacion::Red(format!(
            "estado HTTP {}",
            respuesta.codigo_estado()
        )));
    }
    let cuerpo = respuesta.en_cuerpo();
    if (cuerpo.len() as u64) > limite_de_respuesta_en_bytes {
        return Err(FalloDeComprobacion::Red(format!(
            "respuesta de {} bytes supera el límite de {} bytes",
            cuerpo.len(),
            limite_de_respuesta_en_bytes
        )));
    }
    String::from_utf8(cuerpo)
        .map_err(|e| FalloDeComprobacion::Red(format!("respuesta no es UTF-8 válido: {e}")))
}

/// Arranca la comprobación en el hilo `"aviso-de-version"` y devuelve el receptor del resultado,
/// o `None` si está desactivada o los ajustes no superan la validación.
///
/// Si está desactivada o los ajustes son inválidos, no se llama a `fabricar`.
/// Ningún fallo provoca un pánico: todos se entregan a `registrar` (N7).
pub fn arrancar<F>(
    preferencias: &PreferenciasDeVersion,
    version_local: &'static str,
    fabricar: F,
    registrar: Registro,
) -> Option<mpsc::Receiver<ResultadoDeVersion>>
where
    F: FnOnce(&OrigenDeLasVersiones) -> Box<dyn ConsultaDeVersion>,
{
    if !preferencias.comprobar_version_nueva {
        return None;
    }
    let origen = match OrigenDeLasVersiones::desde_ajustes(&preferencias.ajustes_de_version) {
        Ok(origen) => origen,
        Err(fallo) => {
            registrar(&fallo);
            return None;
        }
    };
    let consulta = fabricar(&origen);
    let (enviar, recibir) = mpsc::channel();
    let registrar_en_el_hilo = Arc::clone(&registrar);
    let hilo = thread::Builder::new()
        .name(NOMBRE_DEL_HILO.to_string())
        .spawn(move || {
            let aviso = decidir(
                comprobar(version_local, &origen, consulta.as_ref()),
                &registrar_en_el_hilo,
            );
            // Si el receptor ya se cerró al salir del programa, no es un fallo.
            let _ = enviar.send(aviso);
        });
    match hilo {
        Ok(_) => Some(recibir),
        Err(error) => {
            registrar(&error);
            None
        }
    }
}

/// Arranca la comprobación de producción de WoDW usando [`ConsultaTor`] y `tracing`.
pub fn arrancar_por_tor(
    cfg: &ConfiguracionActualizaciones,
    cliente: Arc<ClienteTor>,
    runtime: tokio::runtime::Handle,
) -> Option<mpsc::Receiver<ResultadoDeVersion>> {
    let preferencias = PreferenciasDeVersion::desde_configuracion(cfg);
    let limite = preferencias.ajustes_de_version.limite_de_respuesta_en_bytes;
    let registro: Registro = Arc::new(|fallo: &dyn fmt::Display| {
        tracing::info!(error = %fallo, "no se pudo comprobar la versión");
    });
    arrancar(
        &preferencias,
        env!("CARGO_PKG_VERSION"),
        move |_origen| Box::new(ConsultaTor::nueva(cliente, runtime, limite)),
        registro,
    )
}

/// Interpreta los bytes de una respuesta de `releases/latest` y decide si avisar,
/// delegando validación y comparación en `aviso_version_github`.
///
/// # Errors
/// Devuelve [`FalloDeComprobacion`] si los bytes no son UTF-8, los ajustes no son
/// válidos, el JSON no contiene `tag_name` o alguna etiqueta no tiene forma `X.Y.Z`.
pub fn interpretar_bytes_de_respuesta(
    respuesta: &[u8],
    version_local: &str,
    cfg: &ConfiguracionActualizaciones,
) -> Result<Option<AvisoDeVersionNueva>, FalloDeComprobacion> {
    let cuerpo = std::str::from_utf8(respuesta)
        .map_err(|e| FalloDeComprobacion::RespuestaIlegible(format!("UTF-8 inválido: {e}")))?;
    let ajustes = ajustes_desde_configuracion(cfg);
    let origen = OrigenDeLasVersiones::desde_ajustes(&ajustes)?;
    let etiqueta = interpretar_respuesta(cuerpo)?;
    decidir_aviso(version_local, &etiqueta, &origen)
}

/// Convierte el resultado de la biblioteca en lo que espera el programa, registrando cualquier fallo.
fn decidir(
    resultado: Result<Option<AvisoDeVersionNueva>, FalloDeComprobacion>,
    registrar: &Registro,
) -> ResultadoDeVersion {
    resultado.unwrap_or_else(|fallo| {
        registrar(&fallo);
        None
    })
}

#[cfg(test)]
mod pruebas {
    use super::{
        ajustes_desde_configuracion, arrancar, validar_respuesta_http, PreferenciasDeVersion,
        Registro, NOMBRE_DEL_PROGRAMA, REPOSITORIO_DE_VERSIONES_POR_DEFECTO,
    };
    use crate::configuracion::ConfiguracionActualizaciones;
    use crate::maestro::red::RespuestaHttp;
    use aviso_version_github::{
        AjustesDeVersionNueva, ConsultaDeVersion, FalloDeComprobacion, OrigenDeLasVersiones,
        ProgramaQueConsulta,
    };
    use std::cell::Cell;
    use std::sync::{Arc, Mutex};

    /// Versión local usada en las pruebas sin red.
    const VERSION_LOCAL: &str = "1.2.0";

    /// Consulta falsa que devuelve siempre la misma respuesta sin tocar la red.
    struct ConsultaFalsa(Result<String, FalloDeComprobacion>);

    impl ConsultaDeVersion for ConsultaFalsa {
        fn pedir(&self, _url: &str) -> Result<String, FalloDeComprobacion> {
            self.0.clone()
        }
    }

    /// Respuesta JSON de la API con la etiqueta dada.
    fn publicada(etiqueta: &str) -> Result<String, FalloDeComprobacion> {
        Ok(format!(r#"{{"tag_name":"{etiqueta}"}}"#))
    }

    /// Registro de prueba que acumula todos los fallos recibidos.
    fn registro_de_prueba() -> (Registro, Arc<Mutex<Vec<String>>>) {
        let apuntes = Arc::new(Mutex::new(Vec::new()));
        let destino = Arc::clone(&apuntes);
        let registro: Registro = Arc::new(move |fallo: &dyn std::fmt::Display| {
            destino
                .lock()
                .expect("registro no envenenado")
                .push(fallo.to_string());
        });
        (registro, apuntes)
    }

    /// Ejecuta `arrancar` con la consulta falsa y devuelve si se fabricó, el aviso y lo registrado.
    fn arrancar_con(
        preferencias: &PreferenciasDeVersion,
        respuesta: Result<String, FalloDeComprobacion>,
    ) -> (bool, Option<Option<String>>, Vec<String>) {
        let fabricada = Cell::new(false);
        let (registro, apuntes) = registro_de_prueba();
        let canal = arrancar(
            preferencias,
            VERSION_LOCAL,
            |_origen: &OrigenDeLasVersiones| -> Box<dyn ConsultaDeVersion> {
                fabricada.set(true);
                Box::new(ConsultaFalsa(respuesta))
            },
            registro,
        );
        let llegado = canal.map(|recibir| {
            recibir
                .recv()
                .expect("el hilo tiene que enviar un resultado")
                .map(|aviso| aviso.version)
        });
        let registrado = apuntes.lock().expect("registro no envenenado").clone();
        (fabricada.get(), llegado, registrado)
    }

    /// 1. Con la opción desactivada no se fabrica ninguna consulta.
    #[test]
    fn desactivada_no_fabrica_la_consulta() {
        let preferencias = PreferenciasDeVersion {
            comprobar_version_nueva: false,
            ..PreferenciasDeVersion::default()
        };
        assert_eq!(
            arrancar_con(&preferencias, publicada("v9.0.0")),
            (false, None, Vec::new())
        );
    }

    /// 2. Con ajustes no válidos no se fabrica la consulta y el fallo se registra.
    #[test]
    fn ajustes_no_validos_se_registran_sin_fabricar() {
        let preferencias = PreferenciasDeVersion {
            ajustes_de_version: AjustesDeVersionNueva::para_repositorio(""),
            ..PreferenciasDeVersion::default()
        };
        let (fabricada, llegado, registrado) = arrancar_con(&preferencias, publicada("v9.0.0"));
        assert!(!fabricada && llegado.is_none());
        assert_eq!(
            registrado.len(),
            1,
            "el fallo tiene que registrarse: {registrado:?}"
        );
    }

    /// 3. Una versión publicada mayor llega como aviso.
    #[test]
    fn version_mayor_llega_como_aviso() {
        let (fabricada, llegado, registrado) =
            arrancar_con(&PreferenciasDeVersion::default(), publicada("v1.3.0"));
        assert!(fabricada && registrado.is_empty());
        assert_eq!(llegado, Some(Some("1.3.0".to_string())));
    }

    /// 4. La misma versión no produce aviso ni fallo.
    #[test]
    fn misma_version_no_avisa() {
        let (_, llegado, registrado) =
            arrancar_con(&PreferenciasDeVersion::default(), publicada("v1.2.0"));
        assert_eq!(llegado, Some(None));
        assert!(registrado.is_empty());
    }

    /// 5. Un fallo de red no avisa, se registra y no provoca un pánico.
    #[test]
    fn fallo_de_red_se_registra_sin_avisar() {
        let (_, llegado, registrado) = arrancar_con(
            &PreferenciasDeVersion::default(),
            Err(FalloDeComprobacion::Red("sin conexión".into())),
        );
        assert_eq!(llegado, Some(None));
        assert_eq!(
            registrado.len(),
            1,
            "el fallo tiene que registrarse: {registrado:?}"
        );
    }

    /// 6. Las constantes del programa y la configuración por defecto son válidas.
    #[test]
    fn las_constantes_y_los_valores_de_fabrica_son_validos() {
        assert!(ProgramaQueConsulta::nuevo(NOMBRE_DEL_PROGRAMA, "1.0.0").is_ok());
        assert!(
            OrigenDeLasVersiones::desde_ajustes(&AjustesDeVersionNueva::para_repositorio(
                REPOSITORIO_DE_VERSIONES_POR_DEFECTO
            ))
            .is_ok()
        );
        let cfg = ConfiguracionActualizaciones::default();
        let ajustes = ajustes_desde_configuracion(&cfg);
        let origen = OrigenDeLasVersiones::desde_ajustes(&ajustes).expect("ajustes válidos");
        assert_eq!(origen.url_de_consulta(), cfg.url_api);
    }

    /// La validación HTTP de `ConsultaTor` rechaza estados distintos de 200, exceso de tamaño y no UTF-8.
    #[test]
    fn validar_respuesta_http_rechaza_estado_tamano_y_utf8() {
        let ok = RespuestaHttp::nueva(200, &[], b"{}".to_vec());
        assert_eq!(validar_respuesta_http(ok, 16), Ok("{}".to_string()));

        let error_http = RespuestaHttp::nueva(403, &[], b"rate limit".to_vec());
        assert!(matches!(
            validar_respuesta_http(error_http, 1024),
            Err(FalloDeComprobacion::Red(_))
        ));

        let grande = RespuestaHttp::nueva(200, &[], vec![b'a'; 32]);
        assert!(matches!(
            validar_respuesta_http(grande, 16),
            Err(FalloDeComprobacion::Red(_))
        ));

        let no_utf8 = RespuestaHttp::nueva(200, &[], vec![0xff, 0xfe]);
        assert!(matches!(
            validar_respuesta_http(no_utf8, 16),
            Err(FalloDeComprobacion::Red(_))
        ));
    }

    /// URLs de `[actualizaciones]` mal formadas son rechazadas por `OrigenDeLasVersiones::desde_ajustes`.
    #[test]
    fn configuracion_mal_formada_falla_validacion() {
        let cfg = ConfiguracionActualizaciones {
            comprobar_al_iniciar: true,
            url_api: "https://ejemplo.invalid/sin-formato".to_string(),
            url_publicaciones: "https://ejemplo.invalid/".to_string(),
        };
        let ajustes = ajustes_desde_configuracion(&cfg);
        assert!(matches!(
            OrigenDeLasVersiones::desde_ajustes(&ajustes),
            Err(FalloDeComprobacion::AjustesNoValidos(_))
        ));
    }
}
