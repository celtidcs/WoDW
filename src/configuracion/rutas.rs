//! Dónde vive en disco cada cosa que escribe WoDW.
//!
//! WoDW es portable: de serie nada sale de la carpeta del ejecutable. Este
//! módulo es el único sitio que decide esas rutas. Una ruta absoluta de
//! `wodw.toml` se respeta tal cual, porque es una decisión explícita del
//! usuario; una relativa se toma desde la carpeta del ejecutable, nunca desde
//! el directorio actual (que depende de cómo se lance el programa); y un
//! campo sin valor va a una subcarpeta junto al ejecutable.
//!
//! Las funciones reciben la carpeta del programa como parámetro y no tocan el
//! disco, para poder probarlas con una carpeta cualquiera.

use super::{ConfiguracionCanarios, ConfiguracionRegistro, ConfiguracionTor};
use crate::error::{ErrorApp, Resultado};
use std::path::{Path, PathBuf};

/// Subcarpeta junto al ejecutable donde Arti guarda su estado y su caché
/// cuando no hay rutas propias ni carpeta sin rastro (`sin_rastro = false`).
pub const CARPETA_DATOS_TOR: &str = "datos-tor";
/// Subcarpeta del estado de Arti dentro de [`CARPETA_DATOS_TOR`].
const SUBCARPETA_ESTADO_TOR: &str = "estado";
/// Subcarpeta de la caché de Arti dentro de [`CARPETA_DATOS_TOR`].
const SUBCARPETA_CACHE_TOR: &str = "cache";
/// Subcarpeta por defecto de los canarios, junto al ejecutable.
pub const CARPETA_CANARIOS: &str = "wodw-canarios";
/// Archivo por defecto del registro de la sesión, junto al ejecutable.
pub const ARCHIVO_REGISTRO: &str = "wodw-registro.txt";

/// Carpeta del ejecutable en marcha: la raíz de todo lo que escribe WoDW.
///
/// # Errors
/// [`ErrorApp::Configuracion`] si el sistema no da la ruta del ejecutable o
/// esta no tiene carpeta.
pub fn carpeta_del_programa() -> Resultado<PathBuf> {
    let error = |motivo: String| ErrorApp::Configuracion {
        campo: "carpeta del programa".to_string(),
        motivo,
    };
    let ejecutable = std::env::current_exe().map_err(|e| error(e.to_string()))?;
    ejecutable
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| error("el ejecutable no tiene carpeta".to_string()))
}

/// `ruta` tal cual si es absoluta; si es relativa, colgada de
/// `carpeta_programa`.
pub fn resolver_desde_programa(ruta: &Path, carpeta_programa: &Path) -> PathBuf {
    if ruta.is_absolute() {
        ruta.to_path_buf()
    } else {
        carpeta_programa.join(ruta)
    }
}

/// Directorios de estado y de caché que se entregan a Arti.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RutasArti {
    /// Estado: guardias, cerrojo y estado de los transportes enchufables.
    pub estado: PathBuf,
    /// Caché: directorio de la red (SQLite) y descriptores.
    pub cache: PathBuf,
}

/// Rutas de Arti para `tor`. Nunca deja una sin valor: si quedara alguna,
/// Arti usaría la suya por defecto, en la carpeta del usuario y persistente.
/// Las que falten van a [`CARPETA_DATOS_TOR`] junto al ejecutable; con
/// `sin_rastro`, `carpeta_efimera::preparar_sin_rastro` ya las ha rellenado
/// antes con la carpeta efímera.
pub fn rutas_de_arti(tor: &ConfiguracionTor, carpeta_programa: &Path) -> RutasArti {
    let datos = carpeta_programa.join(CARPETA_DATOS_TOR);
    let resolver = |ruta: &Option<PathBuf>, por_defecto: &str| match ruta {
        Some(ruta) => resolver_desde_programa(ruta, carpeta_programa),
        None => datos.join(por_defecto),
    };
    RutasArti {
        estado: resolver(&tor.ruta_estado, SUBCARPETA_ESTADO_TOR),
        cache: resolver(&tor.ruta_cache, SUBCARPETA_CACHE_TOR),
    }
}

/// Directorio donde se siembran los canarios.
pub fn directorio_canarios(canarios: &ConfiguracionCanarios, carpeta_programa: &Path) -> PathBuf {
    canarios.directorio.as_deref().map_or_else(
        || carpeta_programa.join(CARPETA_CANARIOS),
        |ruta| resolver_desde_programa(ruta, carpeta_programa),
    )
}

/// Archivo del registro de la sesión (guardado automático y propuesta del
/// manual).
pub fn ruta_registro(registro: &ConfiguracionRegistro, carpeta_programa: &Path) -> PathBuf {
    registro.ruta_automatica.as_deref().map_or_else(
        || carpeta_programa.join(ARCHIVO_REGISTRO),
        |ruta| resolver_desde_programa(ruta, carpeta_programa),
    )
}
