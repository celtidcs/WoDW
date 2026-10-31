//! En modo sin rastro, el estado y la caché de Arti viven en una
//! carpeta efímera que desaparece al cerrar o en el siguiente arranque.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use wodw::configuracion::ConfiguracionTor;
use wodw::maestro::red::carpeta_efimera::{
    barrer_huerfanas, preparar_sin_rastro, CarpetaEfimera, PREFIJO_CARPETA_EFIMERA,
};

/// Carpeta base propia de cada prueba, para no tocar la temporal real ni
/// chocar con otras pruebas en paralelo. Se borra al soltarla, también si la
/// prueba cae (las mutaciones de control la hacen caer a propósito).
struct Base(PathBuf);

impl Deref for Base {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Base {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn base(nombre: &str) -> Base {
    let ruta = std::env::temp_dir().join(format!(
        "wodw-prueba-sin-rastro-{nombre}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&ruta);
    std::fs::create_dir_all(&ruta).expect("base");
    Base(ruta)
}

fn efimeras(base: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(base)
        .expect("leer base")
        .map(|e| e.expect("entrada").path())
        .filter(|r| {
            r.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(PREFIJO_CARPETA_EFIMERA))
        })
        .collect()
}

#[test]
fn el_estado_y_la_cache_de_arti_van_a_la_carpeta_efimera_y_se_borran_al_cerrar() {
    let base = base("cerrar");
    let mut tor = ConfiguracionTor::default();
    assert!(tor.sin_rastro, "sin rastro por defecto");
    let carpeta = preparar_sin_rastro(&mut tor, &base)
        .expect("preparar")
        .expect("carpeta efímera");
    let ruta = carpeta.ruta().to_path_buf();
    assert!(ruta.starts_with(&base) && ruta.is_dir());
    for destino in [&tor.ruta_estado, &tor.ruta_cache] {
        let destino = destino.as_ref().expect("ruta de Arti");
        assert!(destino.starts_with(&ruta), "{destino:?} fuera de {ruta:?}");
    }
    // Lo que Arti escriba dentro también se va.
    let estado = tor.ruta_estado.clone().expect("estado");
    std::fs::create_dir_all(&estado).expect("estado");
    std::fs::write(estado.join("guards.json"), b"{}").expect("escribir");
    drop(carpeta);
    assert!(!ruta.exists(), "la carpeta sobrevivió al cierre");
}

#[test]
fn con_rutas_propias_o_sin_rastro_desactivado_no_cambia_nada() {
    let base = base("propias");
    let propia = ConfiguracionTor {
        ruta_estado: Some(PathBuf::from("mi/estado")),
        ..Default::default()
    };
    let mut tor = propia.clone();
    assert!(preparar_sin_rastro(&mut tor, &base)
        .expect("preparar")
        .is_none());
    assert_eq!(tor, propia);
    let mut desactivado = ConfiguracionTor {
        sin_rastro: false,
        ..Default::default()
    };
    assert!(preparar_sin_rastro(&mut desactivado, &base)
        .expect("preparar")
        .is_none());
    assert_eq!(desactivado.ruta_estado, None);
    assert!(efimeras(&base).is_empty());
}

#[test]
fn el_arranque_borra_las_huerfanas_y_respeta_la_de_otra_instancia_viva() {
    let base = base("huerfanas");
    let viva = CarpetaEfimera::crear(&base).expect("viva");
    // Lo que deja una sesión que murió de golpe: la carpeta con su cerrojo,
    // que el sistema soltó al morir el proceso.
    let huerfana = base.join(format!("{PREFIJO_CARPETA_EFIMERA}muerta"));
    std::fs::create_dir_all(huerfana.join("estado")).expect("huérfana");
    std::fs::write(huerfana.join("en-uso.lock"), b"").expect("cerrojo");
    std::fs::write(huerfana.join("estado").join("guards.json"), b"{}").expect("estado");
    // Una carpeta ajena con otro nombre no se toca.
    let ajena = base.join("otra-cosa");
    std::fs::create_dir_all(&ajena).expect("ajena");
    assert_eq!(efimeras(&base).len(), 2);
    assert_eq!(barrer_huerfanas(&base), 1);
    assert!(!huerfana.exists(), "la huérfana sigue ahí");
    assert!(viva.ruta().is_dir(), "se borró la de una instancia viva");
    assert!(ajena.is_dir(), "se borró una carpeta ajena");
    drop(viva);
    assert!(efimeras(&base).is_empty());
}
