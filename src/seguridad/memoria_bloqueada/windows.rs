//! Windows: asignador base que reparte memoria desde bloques bloqueados con `VirtualLock`.
//!
//! `talc` reparte las asignaciones dentro de bloques que pide a [`BloquesBloqueados`]; cada
//! bloque se reserva con `VirtualAlloc`, se bloquea **una vez** y vuelve al sistema con
//! `VirtualFree` cuando queda vacío. Bloquear en cada asignación costaba de ×12 (una sola hebra) a
//! ×74 (ocho hebras) frente a no bloquear, porque `VirtualLock` se serializa en el núcleo; con
//! bloques, 121 llamadas en toda la sonda frente a 27 millones (medido con una sonda).

use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::Ordering;

use talc::source::GlobalAllocSource;
use talc::sync::TalcLock;
use talc::DefaultBinning;
use windows_sys::Win32::Foundation::{GetLastError, ERROR_WORKING_SET_QUOTA};
use windows_sys::Win32::System::Memory::{
    GetProcessWorkingSetSizeEx, SetProcessWorkingSetSizeEx, VirtualAlloc, VirtualFree, VirtualLock,
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use super::{notificar_fallo_bloqueo, ESTADO};

/// Tamaño de los bloques que se piden al sistema: 8 MiB. Con 1 MiB, cada fotograma de vídeo
/// 1080p RGBA (8 MiB) pedía y soltaba su propio bloque (×2,8 frente a no bloquear); con 8 MiB,
/// ×0,2 (medido en la sonda). Debe ser potencia de dos (`talc`). Es granularidad interna del
/// asignador, no un ajuste de uso.
pub const TAMANO_BLOQUE: usize = 8 * 1024 * 1024;

/// Paso mínimo con el que se sube el conjunto de trabajo mínimo cuando `VirtualLock` responde
/// `ERROR_WORKING_SET_QUOTA`: 64 MiB, ocho bloques. En la sonda, la decodificación H.264 de 720p
/// llegó a 256 MiB en cuatro subidas; un paso menor multiplicaría las llamadas sin ganar nada.
const PASO_CUOTA: u64 = 64 * 1024 * 1024;

/// Bloquea las páginas de un bloque recién pedido. Si la cuota no alcanza, la sube **una vez**
/// (sin pasar del tope); si aun así no se puede, aplica la política de fallo. No asigna memoria.
fn bloquear_bloque(p: *mut u8, tamano: usize) {
    if p.is_null() || !ESTADO.activo.load(Ordering::SeqCst) {
        return;
    }
    // SAFETY: `p..p+tamano` es la región entera recién confirmada por `VirtualAlloc`.
    if unsafe { VirtualLock(p.cast(), tamano) } != 0 {
        return;
    }
    // SAFETY: lectura inmediata del error de la llamada anterior en este hilo.
    let mut error = unsafe { GetLastError() };
    if error == ERROR_WORKING_SET_QUOTA && ampliar_cuota(tamano as u64) {
        // SAFETY: como arriba.
        if unsafe { VirtualLock(p.cast(), tamano) } != 0 {
            return;
        }
        // SAFETY: como arriba.
        error = unsafe { GetLastError() };
    }
    notificar_fallo_bloqueo(error);
}

/// Sube el conjunto de trabajo mínimo en `max(PASO_CUOTA, falta)` si no supera el tope.
/// Devuelve `true` si lo subió. Límites blandos (sin `QUOTA_LIMITS_HARDWS_*`): el máximo no
/// recorta el proceso. No asigna memoria.
fn ampliar_cuota(falta: u64) -> bool {
    // SAFETY: pseudodescriptor del proceso actual; no hay que cerrarlo.
    let proceso = unsafe { GetCurrentProcess() };
    let (mut minimo, mut maximo, mut banderas) = (0usize, 0usize, 0u32);
    // SAFETY: punteros a variables locales válidas.
    if unsafe { GetProcessWorkingSetSizeEx(proceso, &mut minimo, &mut maximo, &mut banderas) } == 0
    {
        return false;
    }
    let nuevo = (minimo as u64).saturating_add(PASO_CUOTA.max(falta));
    if nuevo > ESTADO.tope_bytes.load(Ordering::SeqCst) {
        return false;
    }
    let Ok(nuevo) = usize::try_from(nuevo) else {
        return false;
    };
    let nuevo_maximo = maximo.max(nuevo.saturating_mul(2));
    // SAFETY: pseudodescriptor del proceso actual y tamaños válidos (mínimo ≤ máximo).
    unsafe { SetProcessWorkingSetSizeEx(proceso, nuevo, nuevo_maximo, 0) != 0 }
}

/// Fuente de bloques de `talc`: memoria del sistema bloqueada al pedirla.
#[derive(Debug)]
pub struct BloquesBloqueados;

// SAFETY: devuelve memoria nueva de `VirtualAlloc` (alineada a la granularidad de reserva, 64 KiB,
// más que la que pide `talc`) o nulo; `dealloc` solo recibe punteros devueltos por `alloc`.
unsafe impl GlobalAlloc for BloquesBloqueados {
    unsafe fn alloc(&self, disposicion: Layout) -> *mut u8 {
        // SAFETY: reserva y confirma una región nueva; no toca memoria existente.
        let p = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                disposicion.size(),
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        }
        .cast::<u8>();
        bloquear_bloque(p, disposicion.size());
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, _disposicion: Layout) {
        // SAFETY: `p` es la base de una región de `VirtualAlloc`; liberarla la desbloquea.
        unsafe { VirtualFree(p.cast(), 0, MEM_RELEASE) };
    }
}

/// Tipo del asignador base de Windows.
pub type AsignadorBase =
    TalcLock<spinning_top::RawSpinlock, GlobalAllocSource<BloquesBloqueados>, DefaultBinning>;

/// Asignador base del proceso en Windows (lo usa `AsignadorSinVolcado`).
pub static BASE: AsignadorBase = TalcLock::new(GlobalAllocSource::with_block_size(
    BloquesBloqueados,
    TAMANO_BLOQUE,
));
