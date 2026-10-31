//! Reintento único de la conexión nada más arrancar Tor (D-12).
//!
//! Con puentes obfs4 y el estado de Arti ya guardado, Arti se declara listo al
//! instante pero durante unos segundos no consigue circuitos hacia servicios
//! onion: las primeras peticiones fallan con «Failed to obtain hidden service
//! circuit» y, pasado ese rato, las mismas salen bien. Este módulo decide, sin
//! red ni reloj, si una conexión fallida merece **un** segundo intento, y
//! ejecuta el bucle sobre una operación de conexión cualquiera para poder
//! probarlo con una simulada.

use crate::configuracion::ConfiguracionRedHttp;
use std::fmt::Display;
use std::future::Future;
use std::time::Duration;

/// Comienzo del mensaje de Arti (`arti_client::ErrorDetail::ObtainHsCircuit`)
/// para el fallo que se reintenta. Arti no expone ese detalle en su API estable
/// sin la función `error_detail`, así que se reconoce por su texto.
pub const ERROR_CIRCUITO_ONION: &str = "Failed to obtain hidden service circuit";

/// Intentos de más que se conceden a una petición. Uno solo: el defecto es un
/// periodo breve tras el arranque, no una red inestable, y más intentos solo
/// alargarían la espera ante un servicio caído.
pub const REINTENTOS_MAXIMOS: u32 = 1;

/// Cómo terminó un intento de conexión fallido.
#[derive(Debug)]
pub enum FalloConexion<E> {
    /// Se agotó el plazo de conexión: no se reintenta, para no doblar la espera.
    TiempoAgotado,
    /// Arti devolvió un error.
    Arti(E),
}

/// Política de reintento tras el arranque, leída de la sección `[red]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoliticaReintento {
    /// Tiempo tras el arranque correcto durante el que se reintenta (cero = nunca).
    pub ventana: Duration,
    /// Espera antes del segundo intento.
    pub pausa: Duration,
}

impl PoliticaReintento {
    /// Política configurada en `[red]`.
    #[must_use]
    pub fn desde_red(red: &ConfiguracionRedHttp) -> Self {
        Self {
            ventana: Duration::from_millis(red.ventana_reintento_tras_arranque_ms),
            pausa: Duration::from_millis(red.pausa_reintento_ms),
        }
    }

    /// Indica si un fallo de conexión con el mensaje `error` merece otro intento.
    ///
    /// Solo si las tres cosas se cumplen: el error es [`ERROR_CIRCUITO_ONION`],
    /// el arranque correcto fue hace como mucho `ventana` (`desde_arranque`;
    /// `None` si Tor no ha arrancado bien) y aún quedan reintentos.
    #[must_use]
    pub fn debe_reintentar(
        &self,
        error: &str,
        desde_arranque: Option<Duration>,
        reintentos_hechos: u32,
    ) -> bool {
        reintentos_hechos < REINTENTOS_MAXIMOS
            && error.contains(ERROR_CIRCUITO_ONION)
            && desde_arranque.is_some_and(|transcurrido| transcurrido <= self.ventana)
    }
}

/// Conecta con `intento` y, si la política lo permite, espera con `dormir` y lo
/// repite. Devuelve el resultado del último intento.
///
/// `desde_arranque` se consulta en el momento del fallo: el tiempo transcurrido
/// desde el arranque correcto de Tor, o `None` si no lo hubo.
///
/// # Errors
/// El [`FalloConexion`] del último intento.
pub async fn conectar_con_reintento<T, E, Intento, FutIntento, Dormir, FutDormir>(
    politica: PoliticaReintento,
    desde_arranque: impl Fn() -> Option<Duration>,
    mut intento: Intento,
    dormir: Dormir,
) -> Result<T, FalloConexion<E>>
where
    E: Display,
    Intento: FnMut() -> FutIntento,
    FutIntento: Future<Output = Result<T, FalloConexion<E>>>,
    Dormir: Fn(Duration) -> FutDormir,
    FutDormir: Future<Output = ()>,
{
    let mut reintentos_hechos = 0;
    loop {
        let fallo = match intento().await {
            Ok(valor) => return Ok(valor),
            Err(fallo) => fallo,
        };
        let FalloConexion::Arti(error) = &fallo else {
            return Err(fallo);
        };
        if !politica.debe_reintentar(&error.to_string(), desde_arranque(), reintentos_hechos) {
            return Err(fallo);
        }
        tracing::info!("circuito onion no disponible nada más arrancar Tor; se reintenta una vez");
        reintentos_hechos += 1;
        dormir(politica.pausa).await;
    }
}
