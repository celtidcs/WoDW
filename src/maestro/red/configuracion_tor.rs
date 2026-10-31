//! Traducción de la sección `[tor]` de `wodw.toml` a la configuración de Arti.

use crate::configuracion::rutas::rutas_de_arti;
use crate::configuracion::{
    ConfiguracionTor, ModoVanguardias, PuentesIntegrados, TransporteEnchufable,
};
use crate::error::{ErrorApp, Resultado};
use arti_client::config::pt::TransportConfigBuilder;
use arti_client::config::{BridgeConfigBuilder, CfgPath, PtTransportName};
use arti_client::TorClientConfig;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use tor_config::ExplicitOrAuto;
use tor_guardmgr::VanguardMode;

/// Líneas oficiales de los puentes integrados (ver la procedencia en el archivo).
const PUENTES_INTEGRADOS: &str = include_str!("../../../recursos/puentes/integrados.toml");
/// Carpeta de los programas de transporte, junto al ejecutable.
const CARPETA_TRANSPORTES: &str = "transportes";
/// Programa de transporte de Tor Project que sirve obfs4 y Snowflake.
const PROGRAMA_LYREBIRD: &str = "lyrebird";

/// Líneas de un tipo de puente integrado.
#[derive(Deserialize)]
struct Lineas {
    lineas: Vec<String>,
}

/// Contenido de `recursos/puentes/integrados.toml`.
#[derive(Deserialize)]
struct Integrados {
    obfs4: Lineas,
    snowflake: Lineas,
}

/// Puentes y transportes que se entregan a Arti.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PuentesEfectivos {
    /// Líneas de puente.
    pub lineas: Vec<String>,
    /// Transportes enchufables, con rutas absolutas.
    pub transportes: Vec<TransporteEnchufable>,
}

/// Puentes y transportes resultantes de `[tor]`, con `carpeta_programa` como
/// carpeta del ejecutable.
///
/// # Errors
/// [`ErrorApp::CircuitoTor`] si falta un programa de transporte necesario.
pub fn configuracion_puentes(
    tor: &ConfiguracionTor,
    carpeta_programa: &Path,
) -> Resultado<PuentesEfectivos> {
    let mut lineas = tor.puentes.clone();
    let mut transportes: Vec<TransporteEnchufable> = tor
        .transportes
        .iter()
        .map(|t| TransporteEnchufable {
            ruta: carpeta_programa.join(&t.ruta),
            ..t.clone()
        })
        .collect();
    let protocolo = match tor.puentes_integrados {
        PuentesIntegrados::Ninguno => None,
        PuentesIntegrados::Obfs4 => Some("obfs4"),
        PuentesIntegrados::Snowflake => Some("snowflake"),
    };
    if let Some(protocolo) = protocolo {
        lineas.extend(lineas_integradas(tor.puentes_integrados)?);
        transportes.push(TransporteEnchufable {
            protocolos: vec![protocolo.to_string()],
            ruta: exigir_lyrebird(carpeta_programa)?,
            argumentos: Vec::new(),
        });
    }
    Ok(PuentesEfectivos {
        lineas,
        transportes,
    })
}

/// Líneas oficiales del tipo de puente integrado.
fn lineas_integradas(tipo: PuentesIntegrados) -> Resultado<Vec<String>> {
    let integrados: Integrados = toml::from_str(PUENTES_INTEGRADOS)
        .map_err(|e| ErrorApp::CircuitoTor(format!("puentes integrados ilegibles: {e}")))?;
    Ok(match tipo {
        PuentesIntegrados::Ninguno => Vec::new(),
        PuentesIntegrados::Obfs4 => integrados.obfs4.lineas,
        PuentesIntegrados::Snowflake => integrados.snowflake.lineas,
    })
}

/// Ruta de `lyrebird` en `transportes/`, que tiene que existir.
fn exigir_lyrebird(carpeta_programa: &Path) -> Resultado<PathBuf> {
    let ruta = carpeta_programa.join(CARPETA_TRANSPORTES).join(format!(
        "{PROGRAMA_LYREBIRD}{}",
        std::env::consts::EXE_SUFFIX
    ));
    if ruta.is_file() {
        return Ok(ruta);
    }
    Err(ErrorApp::CircuitoTor(format!(
        "los puentes integrados necesitan {}, que no está: vuelve a descomprimir la descarga \
         completa de WoDW",
        ruta.display()
    )))
}

/// Carpeta del ejecutable en marcha (de ella cuelgan `transportes/`, las
/// rutas relativas de `[[tor.transportes]]` y las rutas de Arti).
pub use crate::configuracion::rutas::carpeta_del_programa;

/// Construye la configuración de Arti: rutas, puentes, transportes y Vanguards.
/// Las rutas salen de [`rutas_de_arti`]: nunca las predeterminadas de Arti.
///
/// # Errors
/// [`ErrorApp::CircuitoTor`] si una línea de puente o un transporte son
/// inválidos, o si Arti rechaza la configuración resultante.
pub fn construir_configuracion_tor(tor: &ConfiguracionTor) -> Resultado<TorClientConfig> {
    construir_configuracion_arti(tor, &carpeta_del_programa()?)
}

/// Como [`construir_configuracion_tor`], con `carpeta_programa` como carpeta
/// de la que cuelgan `transportes/` y las rutas relativas de los transportes.
///
/// # Errors
/// Los de [`construir_configuracion_tor`].
pub fn construir_configuracion_arti(
    tor: &ConfiguracionTor,
    carpeta_programa: &Path,
) -> Resultado<TorClientConfig> {
    let mut constructor = TorClientConfig::builder();
    let rutas = rutas_de_arti(tor, carpeta_programa);
    constructor
        .storage()
        .state_dir(CfgPath::new_literal(rutas.estado))
        .cache_dir(CfgPath::new_literal(rutas.cache));
    let puentes = configuracion_puentes(tor, carpeta_programa)?;
    for linea in &puentes.lineas {
        let puente = linea.parse::<BridgeConfigBuilder>().map_err(|e| {
            ErrorApp::CircuitoTor(format!("línea de puente inválida «{linea}»: {e}"))
        })?;
        constructor.bridges().bridges().push(puente);
    }
    for transporte in &puentes.transportes {
        constructor
            .bridges()
            .transports()
            .push(construir_transporte(transporte)?);
    }
    constructor
        .vanguards()
        .mode(ExplicitOrAuto::Explicit(modo_arti(tor.vanguardias)));
    constructor
        .build()
        .map_err(|e| ErrorApp::CircuitoTor(format!("configuración Tor rechazada: {e}")))
}

/// Equivalencia entre el modo de WoDW y el de Arti.
fn modo_arti(modo: ModoVanguardias) -> VanguardMode {
    match modo {
        ModoVanguardias::Lite => VanguardMode::Lite,
        ModoVanguardias::Full => VanguardMode::Full,
        ModoVanguardias::Disabled => VanguardMode::Disabled,
    }
}

/// Configura un binario de transporte enchufable gestionado por Arti.
fn construir_transporte(transporte: &TransporteEnchufable) -> Resultado<TransportConfigBuilder> {
    let protocolos = transporte
        .protocolos
        .iter()
        .map(|p| {
            p.parse::<PtTransportName>().map_err(|e| {
                ErrorApp::CircuitoTor(format!("nombre de transporte inválido «{p}»: {e}"))
            })
        })
        .collect::<Resultado<Vec<_>>>()?;
    let mut constructor = TransportConfigBuilder::default();
    constructor
        .protocols(protocolos)
        .path(CfgPath::new_literal(transporte.ruta.clone()))
        .arguments(transporte.argumentos.clone())
        .run_on_startup(false);
    Ok(constructor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tor_guardmgr::VanguardConfig;

    fn modo_resultante(modo: ModoVanguardias) -> VanguardMode {
        let tor = ConfiguracionTor {
            vanguardias: modo,
            ..Default::default()
        };
        let cfg = construir_configuracion_tor(&tor).unwrap();
        let vanguardias: &VanguardConfig = cfg.as_ref();
        vanguardias.mode()
    }

    #[test]
    fn vanguardias_se_aplican_a_la_configuracion_de_arti() {
        assert_eq!(modo_resultante(ModoVanguardias::Lite), VanguardMode::Lite);
        assert_eq!(modo_resultante(ModoVanguardias::Full), VanguardMode::Full);
        assert_eq!(
            modo_resultante(ModoVanguardias::Disabled),
            VanguardMode::Disabled
        );
    }

    #[test]
    fn puente_invalido_falla_temprano() {
        let tor = ConfiguracionTor {
            puentes: vec!["linea_invalida".to_string()],
            ..Default::default()
        };
        assert!(matches!(
            construir_configuracion_tor(&tor),
            Err(ErrorApp::CircuitoTor(_))
        ));
    }
}
