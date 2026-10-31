//! Barreras de los puentes integrados: con `puentes_integrados`, WoDW
//! usa las líneas oficiales de Tor Project y el `lyrebird` de su carpeta
//! `transportes/`; sin él, no toca nada. Sin red: solo la configuración.

use std::path::{Path, PathBuf};
use wodw::configuracion::{
    ConfiguracionTor, ConfiguracionWodw, PuentesIntegrados, TransporteEnchufable,
};
use wodw::maestro::red::configuracion_tor::{
    configuracion_puentes, construir_configuracion_arti, construir_configuracion_tor,
};

/// Carpeta temporal que imita la de WoDW, con (o sin) `transportes/lyrebird`.
fn carpeta(etiqueta: &str, con_lyrebird: bool) -> PathBuf {
    let c = std::env::temp_dir().join(format!("wodw_puentes_{etiqueta}_{}", std::process::id()));
    let t = c.join("transportes");
    std::fs::create_dir_all(&t).expect("carpeta");
    let programa = t.join(format!("lyrebird{}", std::env::consts::EXE_SUFFIX));
    if con_lyrebird {
        std::fs::write(&programa, b"x").expect("lyrebird");
    } else {
        let _ = std::fs::remove_file(&programa);
    }
    c
}

fn tor(integrados: PuentesIntegrados) -> ConfiguracionTor {
    ConfiguracionTor {
        puentes_integrados: integrados,
        ..Default::default()
    }
}

#[test]
fn snowflake_y_obfs4_usan_las_lineas_oficiales_y_lyrebird() {
    let dir = carpeta("tipos", true);
    let lyrebird = dir
        .join("transportes")
        .join(format!("lyrebird{}", std::env::consts::EXE_SUFFIX));
    for (tipo, prefijo, cuantas) in [
        (PuentesIntegrados::Snowflake, "snowflake ", 2),
        (PuentesIntegrados::Obfs4, "obfs4 ", 7),
    ] {
        let p = configuracion_puentes(&tor(tipo), &dir).expect("puentes");
        assert_eq!(p.lineas.len(), cuantas, "{tipo:?}");
        assert!(
            p.lineas.iter().all(|l| l.starts_with(prefijo)),
            "{tipo:?}: {:?}",
            p.lineas
        );
        assert_eq!(
            p.transportes,
            vec![TransporteEnchufable {
                protocolos: vec![prefijo.trim().to_string()],
                ruta: lyrebird.clone(),
                argumentos: Vec::new(),
            }],
            "{tipo:?}"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn las_lineas_oficiales_son_validas_para_arti() {
    for tipo in [PuentesIntegrados::Snowflake, PuentesIntegrados::Obfs4] {
        let dir = carpeta("arti", true);
        let p = configuracion_puentes(&tor(tipo), &dir).expect("puentes");
        // Arti analiza cada línea y el transporte al construir su configuración.
        let cfg = ConfiguracionTor {
            puentes: p.lineas,
            transportes: p.transportes,
            ..Default::default()
        };
        assert!(construir_configuracion_tor(&cfg).is_ok(), "{tipo:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn sin_puentes_integrados_no_cambia_nada() {
    let dir = carpeta("ninguno", true);
    let p = configuracion_puentes(&tor(PuentesIntegrados::Ninguno), &dir).expect("puentes");
    assert!(p.lineas.is_empty() && p.transportes.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn si_falta_lyrebird_se_dice_al_arrancar() {
    let dir = carpeta("falta", false);
    let error = configuracion_puentes(&tor(PuentesIntegrados::Snowflake), &dir)
        .expect_err("sin lyrebird no hay puentes");
    assert!(error.to_string().contains("lyrebird"), "{error}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn los_puentes_propios_se_suman_y_sus_rutas_relativas_salen_de_la_carpeta() {
    let dir = carpeta("propios", true);
    let propio =
        "obfs4 192.0.2.1:443 0123456789ABCDEF0123456789ABCDEF01234567 cert=AAAA iat-mode=0";
    let cfg = ConfiguracionTor {
        puentes: vec![propio.to_string()],
        transportes: vec![TransporteEnchufable {
            protocolos: vec!["obfs4".into()],
            ruta: Path::new("otros").join("mi-lyrebird"),
            argumentos: Vec::new(),
        }],
        puentes_integrados: PuentesIntegrados::Snowflake,
        ..Default::default()
    };
    let p = configuracion_puentes(&cfg, &dir).expect("puentes");
    assert!(p.lineas.contains(&propio.to_string()));
    assert_eq!(p.lineas.len(), 3);
    assert!(p
        .transportes
        .iter()
        .any(|t| t.ruta == dir.join("otros").join("mi-lyrebird")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn la_opcion_se_lee_de_wodw_toml() {
    let cfg = ConfiguracionWodw::desde_texto("[tor]\npuentes_integrados = \"snowflake\"\n")
        .expect("válida");
    assert_eq!(cfg.tor.puentes_integrados, PuentesIntegrados::Snowflake);
    assert_eq!(
        ConfiguracionWodw::default().tor.puentes_integrados,
        PuentesIntegrados::Ninguno
    );
}

/// La configuración real de Arti pasa por los puentes integrados: junto al
/// ejecutable de las pruebas no hay `transportes/lyrebird`, así que pedir
/// Snowflake tiene que fallar diciéndolo (y sin puentes, funcionar).
#[test]
fn la_configuracion_de_arti_usa_los_puentes_integrados() {
    let error = construir_configuracion_tor(&tor(PuentesIntegrados::Snowflake))
        .expect_err("sin lyrebird al lado no hay Snowflake");
    assert!(error.to_string().contains("lyrebird"), "{error}");
    assert!(construir_configuracion_tor(&tor(PuentesIntegrados::Ninguno)).is_ok());
}

/// Los puentes integrados acaban en la configuración que recibe Arti (dos de
/// Snowflake, más el propio si lo hay).
#[test]
fn arti_recibe_los_puentes_integrados() {
    let dir = carpeta("arti_real", true);
    let contar = |cfg: &ConfiguracionTor| {
        let arti = construir_configuracion_arti(cfg, &dir).expect("configuración");
        let puentes: &[tor_guardmgr::bridge::BridgeConfig] = arti.as_ref();
        puentes.len()
    };
    assert_eq!(contar(&tor(PuentesIntegrados::Snowflake)), 2);
    assert_eq!(contar(&tor(PuentesIntegrados::Obfs4)), 7);
    assert_eq!(contar(&tor(PuentesIntegrados::Ninguno)), 0);
    let _ = std::fs::remove_dir_all(dir);
}
