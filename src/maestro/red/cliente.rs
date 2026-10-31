//! Cliente Tor embebido con aislamiento de flujos por pestaña y por sitio.
//!
//! Como en Tor Browser, cada sitio tiene sus propios circuitos: cada pareja
//! (pestaña, sitio) obtiene su propio cliente aislado (`isolated_client`), de
//! modo que dos sitios nunca comparten circuito, ni siquiera visitados desde la
//! misma pestaña, y dos pestañas tampoco. «Rotar el aislamiento» descarta esos
//! clientes: las peticiones siguientes viajan por circuitos nuevos. Los circuitos antiguos no se cierran de
//! inmediato (Arti no expone esa operación en su API estable), pero ya no
//! transportan tráfico de WoDW.

use super::configuracion_tor::{carpeta_del_programa, construir_configuracion_arti};
use super::http::{ejecutar_peticion_en_flujo, PeticionHttp, RespuestaHttp};
use super::plan_arranque::ArranquePorVias;
use super::reintento::{conectar_con_reintento, FalloConexion, PoliticaReintento};
use super::transporte::conectar_tls;
use crate::configuracion::{ConfiguracionRedHttp, ConfiguracionTor, PuentesIntegrados};
use crate::error::{ErrorApp, Resultado};
use arti_client::TorClient;
use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tor_config::Reconfigure;
use tor_rtcompat::PreferredRuntime;
use url::Url;

/// Puerto por omisión de HTTPS.
const PUERTO_HTTPS: u16 = 443;
/// Puerto por omisión de HTTP.
const PUERTO_HTTP: u16 = 80;

/// Cliente Tor concreto sobre el runtime de Tokio.
/// Cliente de Arti con el runtime de Tokio.
pub type ClienteArti = TorClient<PreferredRuntime>;

/// Estado del arranque (bootstrap) de Tor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EstadoArranque {
    /// Progreso entre 0 y 1.
    pub fraccion: f32,
    /// `true` cuando Tor está listo para tráfico de usuario.
    pub listo: bool,
}

/// Clave de aislamiento: cada pareja (pestaña, sitio) tiene sus circuitos.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ClaveAislamiento {
    pestana: u64,
    /// Host del sitio en minúsculas (los nombres no distinguen mayúsculas).
    sitio: String,
}

/// Cliente Tor del Proceso Maestro.
pub struct ClienteTor {
    base: Arc<ClienteArti>,
    aislados: Mutex<HashMap<ClaveAislamiento, Arc<ClienteArti>>>,
    red: ConfiguracionRedHttp,
    /// Sección `[tor]` con la que se creó: base de los cambios de puentes.
    tor: ConfiguracionTor,
    /// Carpeta de la que cuelgan `transportes/` y las rutas de transporte.
    carpeta_programa: PathBuf,
    /// Momento en que terminó bien el último arranque: abre la ventana de
    /// reintento de [`super::reintento`].
    arranque_correcto: Mutex<Option<Instant>>,
}

impl std::fmt::Debug for ClienteTor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClienteTor").finish_non_exhaustive()
    }
}

impl ClienteTor {
    /// Crea el cliente sin conectarse todavía a la red Tor.
    ///
    /// # Errors
    /// [`ErrorApp::CircuitoTor`] si la configuración Tor es inválida y
    /// [`ErrorApp::RedArti`] si no hay runtime Tokio o Arti no puede crearse.
    pub fn nuevo_sin_arranque(
        tor: &ConfiguracionTor,
        red: ConfiguracionRedHttp,
    ) -> Resultado<Self> {
        Self::nuevo_sin_arranque_en(tor, red, &carpeta_del_programa()?)
    }

    /// Como [`Self::nuevo_sin_arranque`], con `carpeta_programa` como carpeta
    /// de la que cuelgan `transportes/` y las rutas relativas de los
    /// transportes (en producción, la del ejecutable).
    ///
    /// # Errors
    /// Los de [`Self::nuevo_sin_arranque`].
    pub fn nuevo_sin_arranque_en(
        tor: &ConfiguracionTor,
        red: ConfiguracionRedHttp,
        carpeta_programa: &Path,
    ) -> Resultado<Self> {
        let runtime = PreferredRuntime::current()
            .map_err(|e| ErrorApp::RedArti(format!("runtime no disponible: {e}")))?;
        let base = TorClient::with_runtime(runtime)
            .config(construir_configuracion_arti(tor, carpeta_programa)?)
            .create_unbootstrapped()
            .map_err(|e| ErrorApp::RedArti(format!("no se pudo crear el cliente Tor: {e}")))?;
        Ok(Self {
            base,
            aislados: Mutex::new(HashMap::new()),
            red,
            tor: tor.clone(),
            carpeta_programa: carpeta_programa.to_path_buf(),
            arranque_correcto: Mutex::new(None),
        })
    }

    /// Cambia los puentes integrados del cliente en marcha, sin reiniciarlo:
    /// `Ninguno` vuelve a la conexión directa (más los puentes propios, si
    /// los hubiera). Arti aplica el cambio entero o nada.
    ///
    /// # Errors
    /// [`ErrorApp::CircuitoTor`] si falta `lyrebird` para esos puentes o si
    /// Arti rechaza el cambio.
    pub fn cambiar_puentes(&self, tipo: PuentesIntegrados) -> Resultado<()> {
        let tor = ConfiguracionTor {
            puentes_integrados: tipo,
            ..self.tor.clone()
        };
        let configuracion = construir_configuracion_arti(&tor, &self.carpeta_programa)?;
        self.base
            .reconfigure(&configuracion, Reconfigure::AllOrNothing)
            .map_err(|e| {
                ErrorApp::CircuitoTor(format!(
                    "Arti no acepta el cambio de puentes: {}",
                    con_causas(&e)
                ))
            })
    }

    /// Conecta con la red Tor y descarga el consenso.
    ///
    /// # Errors
    /// [`ErrorApp::RedArti`] si el arranque falla.
    pub async fn arrancar(&self) -> Resultado<()> {
        self.base
            .bootstrap()
            .await
            .map_err(|e| ErrorApp::RedArti(format!("fallo en el arranque de Tor: {e}")))?;
        *self
            .arranque_correcto
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        Ok(())
    }

    /// Tiempo transcurrido desde el último arranque correcto, o `None` si aún no lo hubo.
    fn desde_arranque_correcto(&self) -> Option<Duration> {
        self.arranque_correcto
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .map(|momento| momento.elapsed())
    }

    /// Progreso actual del arranque.
    pub fn estado_arranque(&self) -> EstadoArranque {
        let estado = self.base.bootstrap_status();
        EstadoArranque {
            fraccion: estado.as_frac(),
            listo: estado.ready_for_traffic(),
        }
    }

    /// Descarta los clientes aislados de todas las pestañas y sitios.
    ///
    /// Devuelve cuántos aislamientos (pareja pestaña y sitio) había activos.
    pub fn rotar_aislamiento(&self) -> usize {
        let mut aislados = self.aislados.lock().unwrap_or_else(PoisonError::into_inner);
        let renovados = aislados.len();
        aislados.clear();
        renovados
    }

    /// Olvida los aislamientos de todos los sitios de una pestaña cerrada.
    pub fn olvidar_pestana(&self, id_pestana: u64) {
        self.aislados
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|clave, _| clave.pestana != id_pestana);
    }

    /// Cliente aislado (circuitos propios) para `sitio` en la pestaña
    /// `id_pestana`; lo crea si no existe.
    pub fn cliente_aislado(&self, id_pestana: u64, sitio: &str) -> Arc<ClienteArti> {
        let clave = ClaveAislamiento {
            pestana: id_pestana,
            sitio: sitio.to_ascii_lowercase(),
        };
        self.aislados
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(clave)
            .or_insert_with(|| self.base.isolated_client())
            .clone()
    }

    /// Cliente aislado con el que se descarga `url` desde la pestaña
    /// `id_pestana`: el del sitio de `url`.
    ///
    /// # Errors
    /// [`ErrorApp::EntradaInvalida`] si la URL no tiene host.
    pub fn cliente_para_url(&self, id_pestana: u64, url: &Url) -> Resultado<Arc<ClienteArti>> {
        let sitio = url.host_str().ok_or(ErrorApp::EntradaInvalida {
            campo: "url",
            motivo: "la dirección no tiene sitio".to_string(),
        })?;
        Ok(self.cliente_aislado(id_pestana, sitio))
    }

    /// Descarga `url` por el circuito aislado de la pestaña y del sitio.
    ///
    /// # Errors
    /// [`ErrorApp::EntradaInvalida`] si la URL no es http/https o viola
    /// `solo_onion`, [`ErrorApp::TiempoAgotado`] si la conexión no se abre a
    /// tiempo, y los errores de [`ejecutar_peticion_en_flujo`]. Nada más
    /// arrancar Tor, la falta de circuito onion se reintenta una vez
    /// ([`super::reintento`]).
    pub async fn obtener(&self, id_pestana: u64, url: &Url) -> Resultado<RespuestaHttp> {
        let destino = Destino::desde_url(url, self.red.solo_onion)?;
        let peticion = PeticionHttp::get(&destino.host, destino.puerto, &destino.ruta)?;
        let cliente = self.cliente_para_url(id_pestana, url)?;
        let plazo = Duration::from_millis(self.red.tiempo_espera_conexion_ms);
        let flujo = conectar_con_reintento(
            PoliticaReintento::desde_red(&self.red),
            || self.desde_arranque_correcto(),
            || async {
                match tokio::time::timeout(
                    plazo,
                    cliente.connect((destino.host.as_str(), destino.puerto)),
                )
                .await
                {
                    Err(_) => Err(FalloConexion::TiempoAgotado),
                    Ok(resultado) => resultado.map_err(FalloConexion::Arti),
                }
            },
            tokio::time::sleep,
        )
        .await
        .map_err(|fallo| match fallo {
            FalloConexion::TiempoAgotado => ErrorApp::TiempoAgotado {
                operacion: "conexión Tor",
                milisegundos: self.red.tiempo_espera_conexion_ms,
            },
            FalloConexion::Arti(e) => {
                ErrorApp::RedArti(mensaje_conexion_fallida(&destino.host, &e.to_string()))
            }
        })?;
        if destino.cifrado {
            let mut tls = conectar_tls(flujo, &destino.host, plazo).await?;
            ejecutar_peticion_en_flujo(&mut tls, &peticion, &self.red).await
        } else {
            let mut flujo = flujo;
            ejecutar_peticion_en_flujo(&mut flujo, &peticion, &self.red).await
        }
    }
}

impl ArranquePorVias for ClienteTor {
    fn cambiar_puentes(&self, tipo: PuentesIntegrados) -> Resultado<()> {
        ClienteTor::cambiar_puentes(self, tipo)
    }

    fn arrancar(&self) -> impl Future<Output = Resultado<()>> + Send {
        ClienteTor::arrancar(self)
    }
}

/// Mensaje de `error` seguido de sus causas («a: b: c»): Arti resume en el
/// primer nivel («Unable to change configuration») y deja el motivo en las
/// causas.
fn con_causas(error: &dyn std::error::Error) -> String {
    let mut mensaje = error.to_string();
    let mut causa = error.source();
    while let Some(c) = causa {
        mensaje.push_str(": ");
        mensaje.push_str(&c.to_string());
        causa = c.source();
    }
    mensaje
}

/// Explicaciones en español de los errores de conexión de Arti más comunes:
/// (fragmento del mensaje original, explicación).
const ERRORES_ARTI: &[(&str, &str)] = &[
    (
        "Invalid onion address",
        "la dirección .onion no es válida (revisa que esté completa)",
    ),
    (
        "Onion Service not found",
        "el servicio .onion no está publicado ahora mismo",
    ),
    (
        "descriptor",
        "no se encontró la descripción del servicio .onion: puede estar apagado",
    ),
    ("timed out", "se agotó el tiempo de espera"),
    ("Connection refused", "el servidor rechazó la conexión"),
    (
        "Could not connect",
        "no se pudo abrir el circuito con el servicio",
    ),
    (
        "not bootstrapped",
        "Tor todavía no ha terminado de conectar",
    ),
];

/// Mensaje de conexión fallida: la explicación en español si se conoce y,
/// entre paréntesis, el mensaje original de Arti para quien quiera el detalle.
pub fn mensaje_conexion_fallida(host: &str, original: &str) -> String {
    let explicacion = ERRORES_ARTI
        .iter()
        .find(|(fragmento, _)| original.contains(fragmento))
        .map_or("error de la red Tor", |(_, explicacion)| explicacion);
    format!("no se pudo conectar con {host}: {explicacion} (detalle técnico: {original})")
}

/// Destino de red extraído y validado de una URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destino {
    /// Host (nombre DNS o dirección onion).
    pub host: String,
    /// Puerto TCP.
    pub puerto: u16,
    /// Ruta y consulta ya codificadas.
    pub ruta: String,
    /// `true` para https.
    pub cifrado: bool,
}

impl Destino {
    /// Valida y descompone una URL.
    ///
    /// # Errors
    /// [`ErrorApp::EntradaInvalida`] si el esquema no es http/https, falta el
    /// host o el destino no es `.onion` con `solo_onion` activo.
    pub fn desde_url(url: &Url, solo_onion: bool) -> Resultado<Self> {
        let cifrado = match url.scheme() {
            "http" => false,
            "https" => true,
            otro => {
                return Err(ErrorApp::EntradaInvalida {
                    campo: "url",
                    motivo: format!("esquema «{otro}» no permitido"),
                })
            }
        };
        let host = url.host_str().ok_or_else(|| ErrorApp::EntradaInvalida {
            campo: "url",
            motivo: "falta el host".to_string(),
        })?;
        if solo_onion && !host.ends_with(".onion") {
            return Err(ErrorApp::EntradaInvalida {
                campo: "url",
                motivo: "la configuración solo permite destinos .onion".to_string(),
            });
        }
        let puerto =
            url.port_or_known_default()
                .unwrap_or(if cifrado { PUERTO_HTTPS } else { PUERTO_HTTP });
        let ruta = match url.query() {
            Some(consulta) => format!("{}?{consulta}", url.path()),
            None => url.path().to_string(),
        };
        Ok(Self {
            host: host.to_string(),
            puerto,
            ruta,
            cifrado,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // La prueba de `rotar_aislamiento` vive en `tests/barreras_circuitos.rs`, que borra y
    // comprueba los directorios temporales de Arti.

    #[test]
    fn destino_rechaza_esquemas_y_respeta_solo_onion() {
        let ftp = Url::parse("ftp://a.onion/").unwrap();
        assert!(Destino::desde_url(&ftp, false).is_err());
        let clara = Url::parse("http://example.com/").unwrap();
        assert!(Destino::desde_url(&clara, true).is_err());
        let d = Destino::desde_url(&Url::parse("https://x.onion/a?b=c d").unwrap(), true).unwrap();
        assert_eq!(
            (d.puerto, d.ruta.as_str(), d.cifrado),
            (443, "/a?b=c%20d", true)
        );
    }
}
