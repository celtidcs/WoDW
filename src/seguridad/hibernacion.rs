//! Aviso de hibernación.
//!
//! El bloqueo de memoria mantiene la memoria de WoDW fuera del archivo de intercambio,
//! pero **no** la protege de la hibernación: al hibernar, el sistema escribe en el disco toda la
//! memoria, también la bloqueada. Este módulo comprueba al arrancar el Maestro si el equipo puede
//! hibernar y, si puede o no se sabe, deja un aviso para que la sesión lo anote una sola vez.
//!
//! - **Windows:** `GetPwrCapabilities` → `SYSTEM_POWER_CAPABILITIES`; puede hibernar si
//!   `SystemS4` (el estado S4 está disponible) **y** `HiberFilePresent` (hay archivo de
//!   hibernación). <https://learn.microsoft.com/en-us/windows/win32/api/powrprof/nf-powrprof-getpwrcapabilities>
//! - **Linux:** `/sys/power/state` lista `disk` si el núcleo admite hibernar
//!   (<https://www.kernel.org/doc/html/latest/admin-guide/pm/sleep-states.html>), y la imagen
//!   necesita intercambio en disco ([`Intercambio::EnDisco`]); con solo zram o sin intercambio
//!   no hay dónde guardarla.
//!
//! Si la comprobación no se puede hacer, el resultado es [`Hibernacion::NoComprobada`], que
//! también avisa: se falla del lado seguro. La lectura se hace solo en el Maestro: el Worker no
//! puede abrir archivos.

use crate::seguridad::memoria_bloqueada::Intercambio;
use std::sync::Mutex;

/// Si el equipo puede hibernar, según lo comprobado al arrancar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hibernacion {
    /// El equipo puede hibernar: la memoria de WoDW podría acabar en el disco.
    Posible,
    /// El equipo no puede hibernar.
    NoPosible,
    /// No se ha podido comprobar (lectura imposible o sistema no contemplado).
    NoComprobada,
}

impl Hibernacion {
    /// `true` si hay que avisar: cuando es posible y cuando no se ha podido comprobar.
    pub fn exige_aviso(self) -> bool {
        !matches!(self, Hibernacion::NoPosible)
    }
}

/// Lo que importa de `SYSTEM_POWER_CAPABILITIES` para saber si Windows puede hibernar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapacidadesEnergia {
    /// `SystemS4`: el sistema admite el estado S4 (hibernación).
    pub estado_s4: bool,
    /// `HiberFilePresent`: existe el archivo de hibernación.
    pub archivo_hibernacion: bool,
}

/// Palabra de `/sys/power/state` que indica que el núcleo admite hibernar.
const ESTADO_HIBERNAR_LINUX: &str = "disk";

/// Decide en Windows a partir de `GetPwrCapabilities` (`None` si la llamada falló).
pub fn decidir_hibernacion_windows(capacidades: Option<CapacidadesEnergia>) -> Hibernacion {
    let Some(capacidades) = capacidades else {
        return Hibernacion::NoComprobada;
    };
    if capacidades.estado_s4 && capacidades.archivo_hibernacion {
        Hibernacion::Posible
    } else {
        Hibernacion::NoPosible
    }
}

/// Decide en Linux a partir del contenido de `/sys/power/state` (`None` si no se pudo leer) y
/// del intercambio activo. La palabra `disk` se reconoce como palabra completa.
pub fn decidir_hibernacion_linux(
    estado_energia: Option<&str>,
    intercambio: Intercambio,
) -> Hibernacion {
    let Some(estado) = estado_energia else {
        return Hibernacion::NoComprobada;
    };
    let admite_hibernar = estado
        .split_whitespace()
        .any(|palabra| palabra == ESTADO_HIBERNAR_LINUX);
    if admite_hibernar && intercambio == Intercambio::EnDisco {
        Hibernacion::Posible
    } else {
        Hibernacion::NoPosible
    }
}

/// Aviso pendiente de anotar; se toma una sola vez por sesión.
static AVISO_PENDIENTE: Mutex<Option<Hibernacion>> = Mutex::new(None);

/// Deja pendiente el aviso si corresponde: solo con `bloquear_memoria` activo (sin bloqueo, la
/// memoria ya puede ir al intercambio y este aviso no añade nada) y si `hibernacion` lo exige.
pub fn preparar_aviso(bloquear_memoria: bool, hibernacion: Hibernacion) {
    if !bloquear_memoria || !hibernacion.exige_aviso() {
        return;
    }
    if let Ok(mut hueco) = AVISO_PENDIENTE.lock() {
        *hueco = Some(hibernacion);
    }
}

/// Devuelve, una sola vez, el aviso pendiente.
pub fn tomar_aviso() -> Option<Hibernacion> {
    AVISO_PENDIENTE
        .lock()
        .ok()
        .and_then(|mut hueco| hueco.take())
}

/// Comprueba si el equipo actual puede hibernar. Hace E/S: solo en el Maestro, al arrancar.
pub fn hibernacion_actual() -> Hibernacion {
    sistema::hibernacion_actual()
}

#[cfg(windows)]
mod sistema {
    use super::{decidir_hibernacion_windows, CapacidadesEnergia, Hibernacion};
    use windows_sys::Win32::System::Power::{GetPwrCapabilities, SYSTEM_POWER_CAPABILITIES};

    pub(super) fn hibernacion_actual() -> Hibernacion {
        // SAFETY: estructura de datos simples, inicializada a cero, de salida para la llamada.
        let mut capacidades: SYSTEM_POWER_CAPABILITIES = unsafe { std::mem::zeroed() };
        // SAFETY: puntero válido a una estructura propia durante toda la llamada.
        let correcta = unsafe { GetPwrCapabilities(&mut capacidades) } != 0;
        decidir_hibernacion_windows(correcta.then_some(CapacidadesEnergia {
            estado_s4: capacidades.SystemS4 != 0,
            archivo_hibernacion: capacidades.HiberFilePresent != 0,
        }))
    }
}

#[cfg(target_os = "linux")]
mod sistema {
    use super::{decidir_hibernacion_linux, Hibernacion};
    use crate::seguridad::memoria_bloqueada::linux::intercambio_actual;

    /// Estados de reposo que admite el núcleo.
    const ESTADO_ENERGIA: &str = "/sys/power/state";

    pub(super) fn hibernacion_actual() -> Hibernacion {
        let estado = std::fs::read_to_string(ESTADO_ENERGIA).ok();
        decidir_hibernacion_linux(estado.as_deref(), intercambio_actual())
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod sistema {
    use super::Hibernacion;

    pub(super) fn hibernacion_actual() -> Hibernacion {
        Hibernacion::NoComprobada
    }
}
