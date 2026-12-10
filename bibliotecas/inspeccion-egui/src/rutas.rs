//! # La carpeta autorizada
//!
//! Todo lo que la inspección lee o escribe en disco por encargo de una petición cae dentro de una
//! sola carpeta, elegida al arrancar. Las rutas de las peticiones son relativas a ella: primero
//! se rechazan por su forma (absolutas, con `..`, con unidad), y después, ya en disco, se
//! comprueba que la ruta real, con los enlaces resueltos, sigue dentro.

use super::fallo::{CodigoDeFallo, Fallo};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Una carpeta existente, con su ruta canónica, fuera de la cual no se lee ni se escribe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarpetaConfinada {
    /// Ruta canónica: absoluta y con los enlaces resueltos.
    raiz: PathBuf,
}

impl CarpetaConfinada {
    /// Toma una carpeta existente como raíz autorizada.
    ///
    /// # Errores
    /// [`CodigoDeFallo::RutaInexistente`] si no existe o no es una carpeta.
    pub fn nueva(ruta: &Path) -> Result<Self, Fallo> {
        let raiz = ruta.canonicalize().map_err(|error| {
            Fallo::nuevo(
                CodigoDeFallo::RutaInexistente,
                format!("la carpeta {} no se puede abrir: {error}", ruta.display()),
            )
        })?;
        if !raiz.is_dir() {
            return Err(Fallo::nuevo(
                CodigoDeFallo::RutaInexistente,
                format!("{} no es una carpeta", raiz.display()),
            ));
        }
        Ok(Self { raiz })
    }

    /// La ruta canónica de la carpeta.
    pub fn raiz(&self) -> &Path {
        &self.raiz
    }

    /// Resuelve la ruta relativa de un archivo que tiene que existir.
    ///
    /// # Errores
    /// [`CodigoDeFallo::RutaNoPermitida`] si la forma no vale o la ruta real sale de la carpeta;
    /// [`CodigoDeFallo::RutaInexistente`] si no existe.
    pub fn archivo_existente(&self, relativa: &str) -> Result<PathBuf, Fallo> {
        let unida = self.raiz.join(forma_relativa_valida(relativa)?);
        let real = unida.canonicalize().map_err(|error| {
            Fallo::nuevo(
                CodigoDeFallo::RutaInexistente,
                format!("«{relativa}» no existe: {error}"),
            )
        })?;
        self.exigir_dentro(&real, relativa)?;
        Ok(real)
    }

    /// Resuelve la ruta relativa de un archivo que se va a escribir.
    ///
    /// La carpeta que lo contiene tiene que existir y estar dentro; si el archivo ya existe,
    /// también él. El destino no puede ser un enlace simbólico, ni siquiera uno colgante o uno
    /// que apunte dentro: escribir a través de él podría crear o cambiar un archivo de fuera.
    ///
    /// # Errores
    /// [`CodigoDeFallo::RutaNoPermitida`] o [`CodigoDeFallo::RutaInexistente`].
    pub fn archivo_para_escribir(&self, relativa: &str) -> Result<PathBuf, Fallo> {
        let forma = forma_relativa_valida(relativa)?;
        let nombre = forma.file_name().ok_or_else(|| {
            Fallo::nuevo(
                CodigoDeFallo::RutaNoPermitida,
                format!("«{relativa}» no nombra un archivo"),
            )
        })?;
        let unida = self.raiz.join(&forma);
        let carpeta = unida.parent().unwrap_or(&self.raiz);
        let carpeta_real = carpeta.canonicalize().map_err(|error| {
            Fallo::nuevo(
                CodigoDeFallo::RutaInexistente,
                format!("la carpeta de «{relativa}» no existe: {error}"),
            )
        })?;
        self.exigir_dentro(&carpeta_real, relativa)?;
        let destino = carpeta_real.join(nombre);
        // Un enlace no se sigue al escribir, apunte adonde apunte: si está colgante, la ruta
        // real no se puede resolver y la escritura crearía su destino, quizá fuera. Sin enlace,
        // el destino es su propia ruta real: un nombre dentro de una carpeta ya comprobada.
        if es_un_enlace(&destino) {
            return Err(Fallo::nuevo(
                CodigoDeFallo::RutaNoPermitida,
                format!("«{relativa}» es un enlace: no se escribe a través de él"),
            ));
        }
        Ok(destino)
    }

    /// Escribe bytes en un archivo dentro de la carpeta.
    ///
    /// # Errores
    /// Los de [`Self::archivo_para_escribir`] y [`CodigoDeFallo::EscrituraFallida`].
    pub fn escribir(&self, relativa: &str, bytes: &[u8]) -> Result<PathBuf, Fallo> {
        let destino = self.archivo_para_escribir(relativa)?;
        colocar_los_bytes(&destino, bytes).map_err(|error| {
            Fallo::nuevo(
                CodigoDeFallo::EscrituraFallida,
                format!("no se pudo escribir «{relativa}»: {error}"),
            )
        })?;
        Ok(destino)
    }

    /// La ruta relativa a la carpeta, con barras `/`, o `None` si está fuera.
    pub fn relativa(&self, ruta: &Path) -> Option<String> {
        let ruta = ruta.canonicalize().unwrap_or_else(|_| ruta.to_path_buf());
        ruta.strip_prefix(&self.raiz).ok().map(|dentro| {
            dentro
                .components()
                .map(|parte| parte.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/")
        })
    }

    /// Falla si `real` no está dentro de la carpeta.
    fn exigir_dentro(&self, real: &Path, relativa: &str) -> Result<(), Fallo> {
        if real.starts_with(&self.raiz) {
            Ok(())
        } else {
            Err(Fallo::nuevo(
                CodigoDeFallo::RutaNoPermitida,
                format!("«{relativa}» sale de la carpeta autorizada"),
            ))
        }
    }
}

/// Dice si `ruta` es un enlace simbólico, colgante o no. Lo que no existe no lo es.
fn es_un_enlace(ruta: &Path) -> bool {
    std::fs::symlink_metadata(ruta).is_ok_and(|datos| datos.file_type().is_symlink())
}

/// Pone `bytes` en `destino` sin seguir un enlace que haya allí.
///
/// Se escribe un temporal nuevo junto al destino (`create_new` no abre nada que ya exista, ni
/// un enlace) y se renombra encima. El renombrado sustituye la entrada del destino, sea un
/// archivo o un enlace, en lugar de escribir adonde apunta: así, un enlace que aparezca después
/// de [`CarpetaConfinada::archivo_para_escribir`] tampoco saca la escritura de la carpeta.
///
/// # Errores
/// Los de crear, escribir o renombrar el temporal; si algo falla, el temporal se borra.
pub(crate) fn colocar_los_bytes(destino: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let (temporal, mut archivo) = loop {
        let temporal = nombre_del_temporal(
            destino,
            std::process::id(),
            SIGUIENTE_TEMPORAL.fetch_add(1, Ordering::Relaxed),
        );
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporal)
        {
            Ok(archivo) => break (temporal, archivo),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let escrito = archivo.write_all(bytes).and_then(|()| archivo.sync_all());
    // En Windows no se renombra encima del destino con el temporal abierto.
    drop(archivo);
    let colocado = escrito.and_then(|()| std::fs::rename(&temporal, destino));
    if colocado.is_err() {
        let _ = std::fs::remove_file(&temporal);
    }
    colocado
}

/// Número del próximo temporal de [`colocar_los_bytes`], común a todo el proceso.
static SIGUIENTE_TEMPORAL: AtomicU64 = AtomicU64::new(0);

/// El número que tomará el próximo temporal, si nadie escribe antes.
#[cfg(all(test, unix))]
pub(crate) fn proximo_temporal() -> u64 {
    SIGUIENTE_TEMPORAL.load(Ordering::Relaxed)
}

/// El temporal número `numero` que el proceso `proceso` escribe junto a `destino`.
///
/// El nombre es previsible: quien pueda crear entradas en la carpeta puede dejar un enlace con
/// él. Por eso [`colocar_los_bytes`] solo abre un temporal que no exista.
pub(crate) fn nombre_del_temporal(destino: &Path, proceso: u32, numero: u64) -> PathBuf {
    let nombre = destino
        .file_name()
        .map(|nombre| nombre.to_string_lossy().into_owned())
        .unwrap_or_default();
    destino.with_file_name(format!(".{nombre}.inspeccion-{proceso}-{numero}"))
}

/// Comprueba la forma de una ruta relativa sin tocar el disco.
///
/// Solo admite componentes normales (y `.`, que no cambia nada): ni raíz, ni unidad, ni `..`.
///
/// # Errores
/// [`CodigoDeFallo::RutaNoPermitida`] si la ruta está vacía o tiene otra forma.
pub(crate) fn forma_relativa_valida(relativa: &str) -> Result<PathBuf, Fallo> {
    let rechazo = |motivo: &str| {
        Fallo::nuevo(
            CodigoDeFallo::RutaNoPermitida,
            format!("«{relativa}»: {motivo}"),
        )
    };
    if relativa.trim().is_empty() {
        return Err(rechazo("la ruta está vacía"));
    }
    let ruta = Path::new(relativa);
    if ruta.is_absolute() || ruta.has_root() {
        return Err(rechazo("tiene que ser relativa a la carpeta autorizada"));
    }
    let mut limpia = PathBuf::new();
    for componente in ruta.components() {
        match componente {
            Component::Normal(parte) => limpia.push(parte),
            Component::CurDir => {}
            Component::ParentDir => return Err(rechazo("no puede subir con «..»")),
            Component::RootDir | Component::Prefix(_) => {
                return Err(rechazo("tiene que ser relativa a la carpeta autorizada"))
            }
        }
    }
    if limpia.as_os_str().is_empty() {
        return Err(rechazo("no nombra nada dentro de la carpeta"));
    }
    Ok(limpia)
}
