//! Aviso de versión nueva.
//!
//! Mantiene la fachada pública usada por la sesión, la interfaz y las barreras,
//! delegando toda la validación y comparación de versiones en
//! [`crate::aviso_de_version`] (que integra `aviso-version-github` 100 % por Tor).

use crate::configuracion::ConfiguracionActualizaciones;

/// Versión nueva disponible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionNueva {
    /// Número de versión (`X.Y.Z`).
    pub version: String,
    /// Enlace a su página de publicación (construido desde la configuración).
    pub enlace: String,
}

/// Interpreta la respuesta de la API y decide si hay que avisar.
///
/// # Errors
/// Descripción si la respuesta no es UTF-8/JSON, no trae etiqueta, la etiqueta
/// no es un número de versión `X.Y.Z` (con `v` opcional) o la configuración no
/// es válida.
pub fn interpretar_ultima_version(
    respuesta: &[u8],
    instalada: &str,
    cfg: &ConfiguracionActualizaciones,
) -> Result<Option<VersionNueva>, String> {
    crate::aviso_de_version::interpretar_bytes_de_respuesta(respuesta, instalada, cfg)
        .map(|opt| {
            opt.map(|aviso| VersionNueva {
                version: aviso.version,
                enlace: aviso.enlace,
            })
        })
        .map_err(|fallo| fallo.to_string())
}
