//! Carpeta efímera para el estado y la caché de Arti (modo sin rastro).
//!
//! Arti guarda por defecto guardias, consenso y descriptores en una carpeta
//! del usuario que sobrevive al cierre y delata que se ha usado Tor. En modo
//! sin rastro se usa en su lugar una carpeta nueva junto al ejecutable (WoDW
//! es portable: nada sale de su carpeta), con un cerrojo de archivo tomado mientras dura la sesión. El
//! cierre normal la borra; si la sesión acaba por pánico o por un corte, la
//! borra el siguiente arranque, que reconoce las huérfanas porque nadie tiene
//! su cerrojo.
//!
//! Es un borrado normal: en un SSD no se puede garantizar que los bloques
//! desaparezcan físicamente.

use crate::configuracion::rutas::carpeta_del_programa;
use crate::configuracion::ConfiguracionTor;
use crate::error::Resultado;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

/// Prefijo de las carpetas efímeras dentro de la carpeta base.
pub const PREFIJO_CARPETA_EFIMERA: &str = "wodw-sin-rastro-";
/// Archivo cuyo cerrojo exclusivo marca la carpeta como en uso.
const ARCHIVO_CERROJO: &str = "en-uso.lock";
/// Subcarpeta del estado de Arti.
const SUBCARPETA_ESTADO: &str = "estado";
/// Subcarpeta de la caché de Arti.
const SUBCARPETA_CACHE: &str = "cache";

/// Carpeta efímera viva: existe y tiene el cerrojo tomado mientras el valor
/// vive; al soltarlo se borra entera.
#[derive(Debug)]
pub struct CarpetaEfimera {
    ruta: PathBuf,
    /// Cerrojo exclusivo; se suelta antes de borrar (Windows no borra un
    /// archivo abierto).
    cerrojo: Option<File>,
}

impl CarpetaEfimera {
    /// Crea una carpeta nueva con nombre aleatorio dentro de `base` y toma su
    /// cerrojo.
    ///
    /// # Errors
    /// Si no se puede crear la carpeta o tomar el cerrojo.
    pub fn crear(base: &Path) -> Resultado<Self> {
        let ruta = base.join(format!(
            "{PREFIJO_CARPETA_EFIMERA}{:016x}",
            rand::random::<u64>()
        ));
        // `create` sin `recursive`: si el nombre ya existe (nadie debería
        // haberlo adivinado), falla en vez de reutilizar una carpeta ajena.
        crear_carpeta_privada(&ruta)?;
        let cerrojo = File::create(ruta.join(ARCHIVO_CERROJO))?;
        cerrojo.try_lock().map_err(std::io::Error::from)?;
        Ok(Self {
            ruta,
            cerrojo: Some(cerrojo),
        })
    }

    /// Ruta de la carpeta.
    pub fn ruta(&self) -> &Path {
        &self.ruta
    }
}

impl Drop for CarpetaEfimera {
    fn drop(&mut self) {
        drop(self.cerrojo.take());
        if let Err(e) = std::fs::remove_dir_all(&self.ruta) {
            tracing::warn!(error = %e, "no se pudo borrar la carpeta sin rastro; la borrará el siguiente arranque");
        }
    }
}

/// Crea la carpeta con permisos solo para el usuario (`0700`): la carpeta
/// del programa puede estar al alcance de otros usuarios.
#[cfg(unix)]
fn crear_carpeta_privada(ruta: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    /// Lectura, escritura y paso solo para el dueño.
    const PERMISOS_SOLO_DUENO: u32 = 0o700;
    std::fs::DirBuilder::new()
        .mode(PERMISOS_SOLO_DUENO)
        .create(ruta)
}

/// Crea la carpeta; en Windows hereda los permisos de la carpeta base.
#[cfg(not(unix))]
fn crear_carpeta_privada(ruta: &Path) -> std::io::Result<()> {
    std::fs::create_dir(ruta)
}

/// `true` si nadie tiene tomado el cerrojo de `carpeta` (o no lo tiene).
fn es_huerfana(carpeta: &Path) -> bool {
    let Ok(cerrojo) = OpenOptions::new()
        .read(true)
        .write(true)
        .open(carpeta.join(ARCHIVO_CERROJO))
    else {
        return true;
    };
    cerrojo.try_lock().is_ok()
}

/// Borra las carpetas efímeras de `base` que dejó una sesión anterior (las
/// que no tienen el cerrojo tomado) y devuelve cuántas borró. Las de otra
/// instancia viva se dejan.
pub fn barrer_huerfanas(base: &Path) -> usize {
    let Ok(entradas) = std::fs::read_dir(base) else {
        return 0;
    };
    entradas
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with(PREFIJO_CARPETA_EFIMERA))
        })
        .map(|e| e.path())
        .filter(|ruta| es_huerfana(ruta))
        .filter(|ruta| match std::fs::remove_dir_all(ruta) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %e, ruta = %ruta.display(), "no se pudo borrar una carpeta sin rastro huérfana");
                false
            }
        })
        .count()
}

/// Si `tor.sin_rastro` está activo y no hay rutas propias, barre las
/// huérfanas de `base`, crea una carpeta efímera y apunta a ella el estado y
/// la caché de Arti. Devuelve la carpeta, que debe vivir toda la sesión.
///
/// # Errors
/// Los de [`CarpetaEfimera::crear`].
pub fn preparar_sin_rastro(
    tor: &mut ConfiguracionTor,
    base: &Path,
) -> Resultado<Option<CarpetaEfimera>> {
    if !tor.sin_rastro || tor.ruta_estado.is_some() || tor.ruta_cache.is_some() {
        return Ok(None);
    }
    let barridas = barrer_huerfanas(base);
    if barridas > 0 {
        tracing::info!(
            barridas,
            "borradas carpetas sin rastro de sesiones anteriores"
        );
    }
    let carpeta = CarpetaEfimera::crear(base)?;
    tor.ruta_estado = Some(carpeta.ruta().join(SUBCARPETA_ESTADO));
    tor.ruta_cache = Some(carpeta.ruta().join(SUBCARPETA_CACHE));
    Ok(Some(carpeta))
}

/// [`preparar_sin_rastro`] con la carpeta del ejecutable como base: lo que usa
/// el arranque, para que la carpeta sin rastro no salga de la de WoDW.
///
/// # Errors
/// Los de [`carpeta_del_programa`] y [`preparar_sin_rastro`].
pub fn preparar_sin_rastro_junto_al_programa(
    tor: &mut ConfiguracionTor,
) -> Resultado<Option<CarpetaEfimera>> {
    preparar_sin_rastro(tor, &carpeta_del_programa()?)
}
