//! WoDW es portable de fábrica: con la configuración por defecto, nada de lo
//! que escribe sale de la carpeta del ejecutable. Una ruta relativa de
//! `wodw.toml` se toma desde esa carpeta y una absoluta se respeta tal cual.
//!
//! Salvo la última, las pruebas usan una carpeta de programa inventada y no
//! tocan el disco.

use std::path::{Path, PathBuf};
use wodw::configuracion::rutas::{
    carpeta_del_programa, directorio_canarios, ruta_registro, rutas_de_arti, RutasArti,
};
use wodw::configuracion::{ConfiguracionCanarios, ConfiguracionRegistro, ConfiguracionTor};
use wodw::maestro::red::carpeta_efimera::preparar_sin_rastro_junto_al_programa;
use wodw::maestro::red::configuracion_tor::construir_configuracion_arti;
use wodw::seguridad::sin_cache_grafica::VARIABLES_SIN_CACHE;

/// Carpeta de programa inventada, absoluta en las dos plataformas.
fn carpeta_programa() -> PathBuf {
    std::env::current_dir()
        .expect("directorio actual")
        .join("programa-portable-de-prueba")
}

/// Ruta absoluta fuera de la carpeta del programa.
fn ruta_absoluta_ajena() -> PathBuf {
    std::env::temp_dir().join("ruta-elegida-por-el-usuario")
}

fn dentro(ruta: &Path, carpeta: &Path) {
    assert!(
        ruta.is_absolute() && ruta.starts_with(carpeta),
        "{ruta:?} fuera de {carpeta:?}"
    );
}

fn todas_dentro(rutas: &RutasArti, carpeta: &Path) {
    dentro(&rutas.estado, carpeta);
    dentro(&rutas.cache, carpeta);
    assert_ne!(
        rutas.estado, rutas.cache,
        "estado y caché en la misma carpeta"
    );
}

#[test]
fn sin_sin_rastro_ni_rutas_arti_guarda_junto_al_ejecutable() {
    let carpeta = carpeta_programa();
    let tor = ConfiguracionTor {
        sin_rastro: false,
        ..Default::default()
    };
    todas_dentro(&rutas_de_arti(&tor, &carpeta), &carpeta);
}

#[test]
fn con_una_sola_ruta_propia_la_otra_tambien_queda_junto_al_ejecutable() {
    let carpeta = carpeta_programa();
    let solo_estado = ConfiguracionTor {
        ruta_estado: Some(PathBuf::from("mi-estado")),
        ..Default::default()
    };
    let rutas = rutas_de_arti(&solo_estado, &carpeta);
    todas_dentro(&rutas, &carpeta);
    assert_eq!(rutas.estado, carpeta.join("mi-estado"));
    let solo_cache = ConfiguracionTor {
        ruta_cache: Some(PathBuf::from("mi-cache")),
        sin_rastro: false,
        ..Default::default()
    };
    let rutas = rutas_de_arti(&solo_cache, &carpeta);
    todas_dentro(&rutas, &carpeta);
    assert_eq!(rutas.cache, carpeta.join("mi-cache"));
}

#[test]
fn las_rutas_relativas_se_toman_desde_el_ejecutable_y_las_absolutas_se_respetan() {
    let carpeta = carpeta_programa();
    let ajena = ruta_absoluta_ajena();
    let tor = ConfiguracionTor {
        ruta_estado: Some(PathBuf::from("datos/estado")),
        ruta_cache: Some(ajena.clone()),
        ..Default::default()
    };
    let rutas = rutas_de_arti(&tor, &carpeta);
    assert_eq!(rutas.estado, carpeta.join("datos/estado"));
    assert_eq!(rutas.cache, ajena);
    let canarios = ConfiguracionCanarios {
        habilitados: true,
        directorio: Some(PathBuf::from("senuelos")),
    };
    assert_eq!(
        directorio_canarios(&canarios, &carpeta),
        carpeta.join("senuelos")
    );
    let registro = ConfiguracionRegistro {
        ruta_automatica: Some(ajena.clone()),
        ..Default::default()
    };
    assert_eq!(ruta_registro(&registro, &carpeta), ajena);
    let registro = ConfiguracionRegistro {
        ruta_automatica: Some(PathBuf::from("registro.txt")),
        ..Default::default()
    };
    assert_eq!(
        ruta_registro(&registro, &carpeta),
        carpeta.join("registro.txt")
    );
}

#[test]
fn canarios_y_registro_por_defecto_van_junto_al_ejecutable() {
    let carpeta = carpeta_programa();
    let canarios = ConfiguracionCanarios {
        habilitados: true,
        directorio: None,
    };
    dentro(&directorio_canarios(&canarios, &carpeta), &carpeta);
    dentro(
        &ruta_registro(&ConfiguracionRegistro::default(), &carpeta),
        &carpeta,
    );
}

#[test]
fn arti_recibe_las_rutas_de_wodw_y_nunca_las_suyas_por_defecto() {
    let carpeta = carpeta_programa();
    let tor = ConfiguracionTor {
        sin_rastro: false,
        ..Default::default()
    };
    let esperadas = rutas_de_arti(&tor, &carpeta);
    let configuracion = format!(
        "{:?}",
        construir_configuracion_arti(&tor, &carpeta).expect("configuración")
    );
    // Las rutas por defecto de Arti (en la carpeta del usuario) se escriben
    // `${ARTI_LOCAL_DATA}` y `${ARTI_CACHE}`. El nombre de la variable, sin
    // `${`, sale siempre: es el resolvedor de rutas que Arti guarda dentro de
    // la configuración, no una ruta en uso.
    for variable in ["${ARTI_LOCAL_DATA}", "${ARTI_CACHE}"] {
        assert!(
            !configuracion.contains(variable),
            "Arti usaría su ruta por defecto ({variable})"
        );
    }
    for ruta in [&esperadas.estado, &esperadas.cache] {
        assert!(
            configuracion.contains(&format!("{ruta:?}")),
            "Arti no recibe {ruta:?}"
        );
    }
}

#[test]
fn la_carpeta_sin_rastro_del_arranque_cuelga_del_ejecutable_y_no_del_temporal() {
    let carpeta = carpeta_del_programa().expect("carpeta del programa");
    let mut tor = ConfiguracionTor::default();
    assert!(tor.sin_rastro, "sin rastro por defecto");
    let efimera = preparar_sin_rastro_junto_al_programa(&mut tor)
        .expect("preparar")
        .expect("carpeta efímera");
    let ruta = efimera.ruta().to_path_buf();
    dentro(&ruta, &carpeta);
    assert!(
        !ruta.starts_with(std::env::temp_dir()),
        "{ruta:?} en el temporal del sistema"
    );
    todas_dentro(&rutas_de_arti(&tor, &carpeta), &ruta);
    drop(efimera);
    assert!(!ruta.exists(), "la carpeta sobrevivió al cierre");
}

#[test]
fn las_caches_de_sombreadores_del_controlador_quedan_desactivadas() {
    // Las dos que se midieron en Linux (Mesa y NVIDIA), con el valor que las
    // apaga según su documentación.
    for esperada in [
        ("MESA_SHADER_CACHE_DISABLE", "true"),
        ("__GL_SHADER_DISK_CACHE", "0"),
    ] {
        assert!(
            VARIABLES_SIN_CACHE.contains(&esperada),
            "falta {esperada:?}"
        );
    }
    // `desactivar_caches_de_sombreadores` no se llama aquí: cambiar el entorno
    // con otras pruebas en marcha en otros hilos no es seguro. Que `main` la
    // llama lo comprueba una medida real arrancando el programa.
}
