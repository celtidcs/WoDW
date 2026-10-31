//! Protección de ventana contra capturas de pantalla y grabadores de escritorio.
//!
//! En Windows, aplica la afinidad de visualización sobre el identificador de ventana
//! nativo (HWND). Intenta primero `WDA_EXCLUDEFROMCAPTURE` (0x11, Windows 10 2004+),
//! que oculta la ventana completamente de la captura dejando visible lo que hay detrás.
//! Si falla (Windows 10 previo a 2004), recurre a `WDA_MONITOR` (0x1) como respaldo,
//! que muestra la ventana en negro ante capturas.
//!
//! En plataformas sin soporte (como Linux con X11 o Wayland),
//! se emite un aviso informativo en el registro de sesión advirtiendo de la limitación.

use crate::configuracion::ConfiguracionSeguridad;

/// Resultado de la aplicación de protección anti-captura.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultadoAntiCaptura {
    /// Ventana excluida totalmente de la captura (Windows 10 2004+).
    ExcluidoDeCaptura,
    /// Ventana protegida con respaldo WDA_MONITOR (se muestra en negro).
    Monitor,
    /// No se pudo aplicar la afinidad nativa en el sistema operativo.
    Fallo(u32),
    /// Plataforma no compatible con afinidad de ventana (ej. Linux).
    NoSoportado,
    /// La protección está desactivada en la configuración.
    Desactivado,
}

impl ResultadoAntiCaptura {
    /// Devuelve el mensaje descriptivo para el registro de sesión si la protección
    /// no está soportada o no pudo aplicarse en la ventana.
    pub fn mensaje_para_registro(&self) -> Option<String> {
        match self {
            Self::NoSoportado => Some(
                "la protección anti-captura de pantalla no está soportada en esta plataforma"
                    .to_string(),
            ),
            Self::Fallo(codigo) => Some(format!(
                "no se pudo aplicar la protección anti-captura en la ventana (código {codigo})"
            )),
            _ => None,
        }
    }
}

/// Aplica la afinidad de captura sobre un HWND nativo de Windows.
///
/// # Invariantes
/// 1. Si el HWND es válido, intenta `WDA_EXCLUDEFROMCAPTURE` (0x11).
/// 2. Si devuelve error, intenta `WDA_MONITOR` (0x1) como respaldo.
/// 3. Verifica con `GetWindowDisplayAffinity` el valor efectivamente establecido.
/// 4. Registra en `tracing` el resultado de la operación.
#[cfg(windows)]
pub fn aplicar_afinidad_captura_hwnd(hwnd: isize) -> ResultadoAntiCaptura {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowDisplayAffinity, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_MONITOR,
    };

    if hwnd == 0 {
        tracing::warn!("manejador HWND nulo para protección anti-captura");
        return ResultadoAntiCaptura::Fallo(0);
    }

    // 1. Intentar WDA_EXCLUDEFROMCAPTURE (0x11, disponible en Windows 10 2004+)
    // SAFETY: El manejador HWND se ha verificado como no nulo. `SetWindowDisplayAffinity`
    // es una llamada Win32 estándar del sistema que no accede a memoria arbitraria de Rust
    // y devuelve 0 si el manejador no es válido o la afinidad no está soportada.
    let res = unsafe { SetWindowDisplayAffinity(hwnd as _, WDA_EXCLUDEFROMCAPTURE) };
    // Código de error del último Set fallido, leído justo tras la llamada (0 si no falló).
    let codigo_primero = if res == 0 {
        // SAFETY: GetLastError no recibe argumentos ni muta memoria de Rust; lee el código
        // del hilo actual fijado por el SetWindowDisplayAffinity inmediatamente anterior.
        unsafe { windows_sys::Win32::Foundation::GetLastError() }
    } else {
        0
    };
    if res != 0 {
        let mut afinidad = 0u32;
        // SAFETY: `afinidad` es una variable local en la pila asignada válidamente a la que
        // se le pasa un puntero mutable exclusivo con tamaño de 4 bytes para recibir el u32 de Win32.
        let leido = unsafe { GetWindowDisplayAffinity(hwnd as _, &mut afinidad) };
        if leido != 0 && afinidad == WDA_EXCLUDEFROMCAPTURE {
            tracing::info!(
                afinidad,
                "protección anti-captura activada (WDA_EXCLUDEFROMCAPTURE)"
            );
            return ResultadoAntiCaptura::ExcluidoDeCaptura;
        }
    }

    // 2. Fallback a WDA_MONITOR (0x1) para versiones anteriores
    tracing::info!(
        codigo = codigo_primero,
        "WDA_EXCLUDEFROMCAPTURE no admitido; recurriendo a WDA_MONITOR como respaldo"
    );
    // SAFETY: Misma garantía que el primer intento: HWND no nulo, llamada Win32 al sistema.
    let res_fallback = unsafe { SetWindowDisplayAffinity(hwnd as _, WDA_MONITOR) };
    let codigo = if res_fallback == 0 {
        // SAFETY: igual que arriba, inmediatamente tras el Set fallido.
        unsafe { windows_sys::Win32::Foundation::GetLastError() }
    } else {
        0
    };
    if res_fallback != 0 {
        let mut afinidad = 0u32;
        // SAFETY: `afinidad` es una variable local en la pila asignada válidamente de tamaño u32.
        let leido = unsafe { GetWindowDisplayAffinity(hwnd as _, &mut afinidad) };
        if leido != 0 && afinidad == WDA_MONITOR {
            tracing::info!(
                afinidad,
                "protección anti-captura activada con respaldo (WDA_MONITOR)"
            );
            return ResultadoAntiCaptura::Monitor;
        }
    }

    tracing::warn!(
        codigo,
        "no se pudo aplicar la afinidad anti-captura en la ventana"
    );
    ResultadoAntiCaptura::Fallo(codigo)
}

/// En sistemas que no son Windows, emite el aviso informativo normativo.
#[cfg(not(windows))]
pub fn aplicar_afinidad_captura_hwnd(_hwnd: isize) -> ResultadoAntiCaptura {
    emitir_aviso_sin_soporte();
    ResultadoAntiCaptura::NoSoportado
}

/// Emite aviso informativo de que la plataforma no dispone de afinidad de ventana.
pub fn emitir_aviso_sin_soporte() {
    tracing::info!("la protección anti-captura de pantalla no está soportada en esta plataforma");
}

/// Decide y aplica la protección anti-captura según la configuración.
///
/// Separa la decisión (pura, comprobable en `cargo test`) de la obtención del manejador
/// nativo: `obtener_hwnd` solo se invoca si `cfg.anti_captura` está activo y la plataforma
/// tiene afinidad de ventana. Devuelve `Desactivado` sin tocar nada si la opción está apagada.
pub fn aplicar_segun_configuracion(
    cfg: &ConfiguracionSeguridad,
    obtener_hwnd: impl FnOnce() -> Option<isize>,
) -> ResultadoAntiCaptura {
    if !cfg.anti_captura {
        return ResultadoAntiCaptura::Desactivado;
    }

    #[cfg(windows)]
    {
        match obtener_hwnd() {
            Some(hwnd) => aplicar_afinidad_captura_hwnd(hwnd),
            None => ResultadoAntiCaptura::Fallo(0),
        }
    }

    #[cfg(not(windows))]
    {
        let _ = obtener_hwnd;
        emitir_aviso_sin_soporte();
        ResultadoAntiCaptura::NoSoportado
    }
}

/// Configura la protección anti-captura de la ventana principal a partir de la configuración.
///
/// Solo extrae el manejador nativo de `CreationContext` y delega la decisión en
/// [`aplicar_segun_configuracion`].
pub fn configurar_anti_captura(
    contexto: &eframe::CreationContext<'_>,
    cfg: &ConfiguracionSeguridad,
) -> ResultadoAntiCaptura {
    aplicar_segun_configuracion(cfg, || hwnd_de_contexto(contexto))
}

/// Obtiene el HWND de la ventana creada por eframe (solo Windows).
#[cfg(windows)]
fn hwnd_de_contexto(contexto: &eframe::CreationContext<'_>) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match contexto.window_handle() {
        Ok(handle) => match handle.as_raw() {
            RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
            _ => {
                tracing::warn!("manejador de ventana no es Win32");
                None
            }
        },
        Err(e) => {
            tracing::warn!(error = %e, "no se pudo obtener el manejador de ventana nativo");
            None
        }
    }
}

/// Sin Windows no hay manejador que extraer.
#[cfg(not(windows))]
fn hwnd_de_contexto(_contexto: &eframe::CreationContext<'_>) -> Option<isize> {
    None
}
