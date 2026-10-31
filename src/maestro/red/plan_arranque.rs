//! Puentes automáticos: por qué vías se intenta conectar con Tor y en qué orden.
//!
//! Si el usuario no ha elegido puentes, WoDW intenta primero la conexión
//! directa; si en `[tor] segundos_por_intento` no llega o falla, cambia los
//! puentes del cliente ya creado (sin reiniciar) a Snowflake y después a obfs4.
//! Snowflake va antes porque no necesita direcciones de puente que un censor
//! pueda haber bloqueado; obfs4 queda de último recurso. Una elección
//! explícita del usuario (puentes integrados, puentes propios o
//! `puentes_automaticos = false`) deja un único intento y sin plazo: quien ha
//! elegido no pierde la conexión porque Tor tarde.
//!
//! El arranque es uno solo para todas las vías: al agotarse un plazo no se
//! cancela, se cambian los puentes y se sigue esperando al mismo arranque.
//! Cancelarlo no serviría: Arti suelta el cerrojo de su carpeta de estado al
//! abandonar un arranque, y sin ese cerrojo no deja activar puentes
//! («another instance of Arti has the lock: bridges configured», medido el
//! 22/10 con el programa real). Solo si el arranque termina con error se
//! empieza otro para la vía siguiente.
//!
//! El plan es puro y el recorrido depende solo del rasgo [`ArranquePorVias`],
//! así que ambos se prueban sin red.

use crate::configuracion::{ConfiguracionTor, PuentesIntegrados};
use crate::error::{ErrorApp, Resultado};
use std::future::Future;
use std::time::Duration;

/// Vía por la que se intenta conectar con Tor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViaConexion {
    /// Directamente a la red Tor, sin puentes.
    Directa,
    /// Puentes Snowflake integrados.
    Snowflake,
    /// Puentes obfs4 integrados.
    Obfs4,
    /// Los puentes que el usuario ha escrito en `[tor] puentes`.
    PuentesPropios,
}

impl ViaConexion {
    /// Puentes integrados que hay que poner en el cliente para usar esta vía;
    /// `None` para los puentes propios, que solo se usan tal como se
    /// configuraron.
    pub fn puentes_integrados(self) -> Option<PuentesIntegrados> {
        match self {
            Self::Directa => Some(PuentesIntegrados::Ninguno),
            Self::Snowflake => Some(PuentesIntegrados::Snowflake),
            Self::Obfs4 => Some(PuentesIntegrados::Obfs4),
            Self::PuentesPropios => None,
        }
    }
}

/// Orden de las vías automáticas (ver el comentario del módulo).
const VIAS_AUTOMATICAS: [ViaConexion; 3] = [
    ViaConexion::Directa,
    ViaConexion::Snowflake,
    ViaConexion::Obfs4,
];

/// Un intento que no llegó a conectar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FalloIntento {
    /// Vía probada.
    pub via: ViaConexion,
    /// Por qué falló (error de Arti, plazo agotado o puentes que no se
    /// pudieron poner).
    pub motivo: String,
}

/// Vías que se van a probar, en orden, y el plazo de cada una.
///
/// Invariante: hay al menos una vía, y hay plazo solo si hay más de una (es
/// decir, solo en modo automático).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanArranque {
    vias: Vec<ViaConexion>,
    plazo_por_intento: Option<Duration>,
}

impl PlanArranque {
    /// Plan que corresponde a la sección `[tor]`.
    pub fn desde_configuracion(tor: &ConfiguracionTor) -> Self {
        match via_elegida(tor) {
            Some(via) => Self {
                vias: vec![via],
                plazo_por_intento: None,
            },
            None => Self {
                vias: VIAS_AUTOMATICAS.to_vec(),
                plazo_por_intento: Some(Duration::from_secs(tor.segundos_por_intento)),
            },
        }
    }

    /// Vías en el orden en que se prueban.
    pub fn vias(&self) -> &[ViaConexion] {
        &self.vias
    }

    /// Plazo de cada intento; `None` si se espera lo que haga falta.
    pub fn plazo_por_intento(&self) -> Option<Duration> {
        self.plazo_por_intento
    }
}

/// La vía que el usuario ha fijado, o `None` si se deja a WoDW elegir.
fn via_elegida(tor: &ConfiguracionTor) -> Option<ViaConexion> {
    match tor.puentes_integrados {
        PuentesIntegrados::Snowflake => return Some(ViaConexion::Snowflake),
        PuentesIntegrados::Obfs4 => return Some(ViaConexion::Obfs4),
        PuentesIntegrados::Ninguno => {}
    }
    if !tor.puentes.is_empty() {
        return Some(ViaConexion::PuentesPropios);
    }
    (!tor.puentes_automaticos).then_some(ViaConexion::Directa)
}

/// Lo que el recorrido necesita de un cliente Tor: cambiar sus puentes y
/// arrancar con los que tenga puestos.
pub trait ArranquePorVias {
    /// Pone en el cliente ya creado los puentes integrados `tipo` (o ninguno).
    ///
    /// # Errors
    /// Si los puentes no se pueden poner (por ejemplo, falta `lyrebird`).
    fn cambiar_puentes(&self, tipo: PuentesIntegrados) -> Resultado<()>;

    /// Conecta con la red Tor; un cambio de puentes durante el arranque se
    /// aplica al arranque en curso.
    fn arrancar(&self) -> impl Future<Output = Resultado<()>> + Send;
}

/// Prueba las vías de `plan` en orden hasta que una conecta y la devuelve.
/// `al_probar` se llama al empezar cada intento (para mostrarlo); una vía
/// cuyos puentes no se pueden poner se salta sin anunciarla. El arranque
/// sigue vivo entre vías (ver el comentario del módulo).
///
/// # Errors
/// Los fallos de todas las vías, en orden, si ninguna conecta.
pub async fn recorrer_plan<C: ArranquePorVias>(
    cliente: &C,
    plan: &PlanArranque,
    mut al_probar: impl FnMut(ViaConexion),
) -> Result<ViaConexion, Vec<FalloIntento>> {
    let mut fallos = Vec::new();
    let mut arranque = Box::pin(cliente.arrancar());
    for (indice, &via) in plan.vias().iter().enumerate() {
        // El cliente se creó con la configuración tal cual: la primera vía ya
        // está puesta.
        if indice > 0 {
            if let Err(e) = poner_via(cliente, via) {
                tracing::warn!(?via, error = %e, "no se pudo preparar la vía; se salta");
                fallos.push(FalloIntento {
                    via,
                    motivo: e.to_string(),
                });
                continue;
            }
        }
        al_probar(via);
        let error = match plan.plazo_por_intento() {
            None => arranque.as_mut().await.err(),
            Some(plazo) => match tokio::time::timeout(plazo, arranque.as_mut()).await {
                Ok(resultado) => resultado.err(),
                // El arranque sigue vivo: la vía siguiente lo reaprovecha.
                Err(_) => {
                    fallos.push(FalloIntento {
                        via,
                        motivo: plazo_agotado(plazo).to_string(),
                    });
                    tracing::info!(?via, "la vía no conectó a tiempo");
                    continue;
                }
            },
        };
        let Some(error) = error else {
            return Ok(via);
        };
        // Este arranque ha terminado con error: la vía siguiente necesita otro.
        arranque = Box::pin(cliente.arrancar());
        tracing::info!(?via, error = %error, "la vía no conectó");
        fallos.push(FalloIntento {
            via,
            motivo: error.to_string(),
        });
    }
    Err(fallos)
}

/// Pone en el cliente los puentes de `via`.
fn poner_via<C: ArranquePorVias>(cliente: &C, via: ViaConexion) -> Resultado<()> {
    match via.puentes_integrados() {
        Some(tipo) => cliente.cambiar_puentes(tipo),
        None => Err(ErrorApp::CircuitoTor(
            "los puentes propios no se cambian automáticamente".to_string(),
        )),
    }
}

/// Error de un intento cuyo plazo se ha agotado.
fn plazo_agotado(plazo: Duration) -> ErrorApp {
    ErrorApp::TiempoAgotado {
        operacion: "arranque de Tor",
        milisegundos: u64::try_from(plazo.as_millis()).unwrap_or(u64::MAX),
    }
}
