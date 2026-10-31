//! Linux: `mlockall` del proceso entero si `RLIMIT_MEMLOCK` alcanza.

use std::path::Path;

use super::{
    analizar_intercambio, decidir_bloqueo_linux, es_dispositivo_zram, AvisoBloqueo, DecisionLinux,
    Intercambio,
};

/// Ruta de la tabla de intercambio activo del núcleo.
const PROC_SWAPS: &str = "/proc/swaps";
/// Carpeta de dispositivos de bloque del núcleo (`/sys/block/zram0` existe si zram0 es zram).
const SYS_BLOCK: &str = "/sys/block";

/// Intenta bloquear toda la memoria del proceso. `tope_proceso` es el tope de memoria del
/// proceso (`RLIMIT_AS` en el Worker; `None` en el Maestro, que no tiene). Devuelve el aviso
/// para la sesión si no se bloquea o falla; `None` si quedó bloqueado.
///
/// `mlockall` no se hereda por `fork` y se borra en `execve` (`mlock(2)`): cada ejecutable lo
/// llama por su cuenta.
pub fn bloquear_proceso(tope_proceso: Option<u64>) -> Option<AvisoBloqueo> {
    let limite = limite_memlock();
    if decidir_bloqueo_linux(limite, tope_proceso) == DecisionLinux::NoBloquear {
        return Some(AvisoBloqueo::LinuxSinBloqueo {
            limite_bytes: limite,
            intercambio: intercambio_actual(),
        });
    }
    // SAFETY: llamada sin punteros. MCL_ONFAULT: las páginas futuras se bloquean al tocarlas,
    // no al reservarlas (las reservas grandes, como la pila del hilo del Worker, no se
    // convierten en memoria ocupada).
    if unsafe { libc::mlockall(libc::MCL_CURRENT | libc::MCL_FUTURE | libc::MCL_ONFAULT) } == 0 {
        return None;
    }
    Some(AvisoBloqueo::LinuxFallo {
        errno: std::io::Error::last_os_error().raw_os_error().unwrap_or(0),
    })
}

/// Límite blando de `RLIMIT_MEMLOCK` (`None` = infinito). Si no se puede leer, `Some(0)`: se
/// trata como insuficiente.
pub fn limite_memlock() -> Option<u64> {
    let mut limite = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: estructura de salida válida.
    if unsafe { libc::getrlimit(libc::RLIMIT_MEMLOCK, &mut limite) } != 0 {
        return Some(0);
    }
    (limite.rlim_cur != libc::RLIM_INFINITY).then_some(limite.rlim_cur)
}

/// Intercambio activo ahora mismo según `/proc/swaps`. Si no se puede leer, cuenta como disco.
pub fn intercambio_actual() -> Intercambio {
    match std::fs::read_to_string(PROC_SWAPS) {
        Ok(tabla) => analizar_intercambio(&tabla, es_zram),
        Err(_) => Intercambio::EnDisco,
    }
}

/// `true` si la ruta es un dispositivo zram que el núcleo confirma en `/sys/block`.
fn es_zram(ruta: &str) -> bool {
    es_dispositivo_zram(ruta, |nombre| Path::new(SYS_BLOCK).join(nombre).exists())
}
