//! Direcciones onion «gemelas»: imitaciones de una dirección verificada.
//!
//! Quien suplanta un servicio onion genera claves hasta que su dirección
//! empieza (y a veces termina) igual que la auténtica, porque la gente solo
//! mira los extremos. Este módulo decide, sin red ni interfaz, si una dirección
//! se parece así a alguna de las verificadas sin ser ella.

use crate::configuracion::{ConfiguracionSeguridad, ConfiguracionWodw, Fiabilidad};

/// Sufijo de los servicios onion.
const SUFIJO_ONION: &str = ".onion";

/// Dirección verificada con la que se compara: su etiqueta onion v3 y la URL
/// que se ofrece abrir en lugar de la gemela.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DireccionVerificada {
    /// Etiqueta v3 en minúsculas, sin subdominios ni `.onion`.
    etiqueta: String,
    /// URL de inicio del sitio verificado (`esquema://host/`).
    url_inicio: String,
}

impl DireccionVerificada {
    /// Construye la entrada a partir de una URL verificada. Devuelve `None` si
    /// la URL no apunta a un servicio onion.
    pub fn desde_url(url: &str) -> Option<Self> {
        let analizada = url::Url::parse(url).ok()?;
        let etiqueta = etiqueta_onion(analizada.host_str()?)?;
        let url_inicio = format!("{}://{}/", analizada.scheme(), analizada.host_str()?);
        Some(Self {
            etiqueta,
            url_inicio,
        })
    }

    /// URL de inicio del sitio verificado.
    pub fn url_inicio(&self) -> &str {
        &self.url_inicio
    }
}

/// Direcciones onion verificadas de la configuración: buscadores y accesos
/// directos con fiabilidad «verificado». Los que no son onion no cuentan.
pub fn verificadas_de(cfg: &ConfiguracionWodw) -> Vec<DireccionVerificada> {
    let motores = cfg
        .motores
        .lista
        .iter()
        .filter(|m| m.fiabilidad == Fiabilidad::Verificado)
        .map(|m| m.plantilla.as_str());
    let accesos = cfg
        .accesos
        .lista
        .iter()
        .filter(|a| a.fiabilidad == Fiabilidad::Verificado)
        .map(|a| a.url.as_str());
    motores
        .chain(accesos)
        .filter_map(DireccionVerificada::desde_url)
        .collect()
}

/// Devuelve la dirección verificada de la que `url` es gemela, o `None` si no
/// lo es de ninguna (incluido el caso de que sea la propia verificada o un
/// subdominio suyo, o de que no sea una dirección onion).
pub fn buscar_gemela<'a>(
    url: &str,
    verificadas: &'a [DireccionVerificada],
    umbral: &ConfiguracionSeguridad,
) -> Option<&'a DireccionVerificada> {
    let etiqueta = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().and_then(etiqueta_onion))?;
    if verificadas.iter().any(|v| v.etiqueta == etiqueta) {
        return None;
    }
    verificadas
        .iter()
        .find(|v| se_parecen(&etiqueta, &v.etiqueta, umbral))
}

/// `true` si dos etiquetas distintas comparten un principio o un final de la
/// longitud que fija `umbral`. El final se compara sin el último carácter, que
/// en v3 es siempre la `d` de la versión.
fn se_parecen(a: &str, b: &str, umbral: &ConfiguracionSeguridad) -> bool {
    let principio = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let (sin_version_a, sin_version_b) = (sin_ultimo(a), sin_ultimo(b));
    let final_ = sin_version_a
        .bytes()
        .rev()
        .zip(sin_version_b.bytes().rev())
        .take_while(|(x, y)| x == y)
        .count();
    principio >= umbral.gemela_caracteres_principio || final_ >= umbral.gemela_caracteres_final
}

/// `texto` sin su último carácter (vacío si ya lo estaba).
fn sin_ultimo(texto: &str) -> &str {
    texto
        .char_indices()
        .last()
        .map_or(texto, |(posicion, _)| &texto[..posicion])
}

/// Etiqueta onion (la parte anterior a `.onion`, sin subdominios) en
/// minúsculas, o `None` si `host` no es un servicio onion.
fn etiqueta_onion(host: &str) -> Option<String> {
    let host = host.to_ascii_lowercase();
    let sin_sufijo = host.strip_suffix(SUFIJO_ONION)?;
    sin_sufijo.rsplit('.').next().map(str::to_string)
}
