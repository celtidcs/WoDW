//! Comprobación previa de las bibliotecas de ventana necesarias en Linux
//! (`D-2026-10-31-1`).
//!
//! Antes de invocar `eframe::run_native`, comprueba si el sistema dispone de
//! las bibliotecas compartidas de X11/teclado/cursor que requiere `winit` en
//! Linux para emitir un error claro en español en lugar de un pánico interno.

/// Bibliotecas compartidas necesarias para abrir la ventana gráfica en Linux,
/// emparejadas con su paquete equivalente en Debian y Ubuntu.
pub const BIBLIOTECAS_VENTANA_LINUX: &[(&str, &str)] = &[
    ("libxkbcommon-x11.so.0", "libxkbcommon-x11-0"),
    ("libxcb-xkb.so.1", "libxcb-xkb1"),
    ("libxcursor.so.1", "libxcursor1"),
];

/// Construye el diagnóstico en español si falta alguna biblioteca gráfica.
///
/// Función pura independiente de la plataforma para poder probar el formato y
/// los nombres de paquetes tanto en Windows como en Linux.
///
/// # Errors
/// Devuelve un mensaje legible en español enumerando las bibliotecas faltantes
/// y los paquetes recomendados para Debian/Ubuntu si `faltantes` no está vacío.
pub fn diagnosticar_bibliotecas_faltantes(faltantes: &[(&str, &str)]) -> Result<(), String> {
    if faltantes.is_empty() {
        return Ok(());
    }
    let lista_bibliotecas: Vec<&str> = faltantes.iter().map(|(bib, _)| *bib).collect();
    let lista_paquetes: Vec<&str> = faltantes.iter().map(|(_, paquete)| *paquete).collect();
    Err(format!(
        "faltan bibliotecas gráficas necesarias en Linux para abrir la ventana ({}).\n\
         En Debian o Ubuntu, instálalas con:\n  sudo apt install {}",
        lista_bibliotecas.join(", "),
        lista_paquetes.join(" ")
    ))
}

/// Comprueba mediante `dlopen` si están disponibles las bibliotecas gráficas
/// requeridas en Linux antes de arrancar `eframe`.
///
/// # Errors
/// Devuelve el diagnóstico de [`diagnosticar_bibliotecas_faltantes`] si alguna
/// de las bibliotecas de [`BIBLIOTECAS_VENTANA_LINUX`] no se puede cargar.
#[cfg(target_os = "linux")]
pub fn comprobar_bibliotecas_ventana() -> Result<(), String> {
    let faltantes: Vec<(&str, &str)> = BIBLIOTECAS_VENTANA_LINUX
        .iter()
        .copied()
        .filter(|(biblioteca, _)| !biblioteca_disponible(biblioteca))
        .collect();
    diagnosticar_bibliotecas_faltantes(&faltantes)
}

/// Intenta abrir la biblioteca compartida con `dlopen` y la cierra de inmediato.
#[cfg(target_os = "linux")]
fn biblioteca_disponible(nombre: &str) -> bool {
    let Ok(nombre_c) = std::ffi::CString::new(nombre) else {
        return false;
    };
    // SAFETY: `nombre_c` es una cadena terminada en nulo válida durante toda
    // la llamada; si `dlopen` devuelve un manejador válido, se libera de
    // inmediato con `dlclose` sin retener símbolos ni punteros.
    unsafe {
        let manejador = libc::dlopen(nombre_c.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if manejador.is_null() {
            false
        } else {
            libc::dlclose(manejador);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_faltantes_devuelve_ok() {
        assert!(diagnosticar_bibliotecas_faltantes(&[]).is_ok());
    }

    #[test]
    fn con_todas_las_bibliotecas_faltantes_incluye_paquetes_debian_ubuntu() {
        let mensaje = diagnosticar_bibliotecas_faltantes(BIBLIOTECAS_VENTANA_LINUX)
            .expect_err("debe devolver error cuando faltan bibliotecas");
        assert!(mensaje.contains("faltan bibliotecas gráficas necesarias en Linux"));
        assert!(mensaje.contains("libxkbcommon-x11.so.0"));
        assert!(mensaje.contains("libxcb-xkb.so.1"));
        assert!(mensaje.contains("libxcursor.so.1"));
        assert!(mensaje.contains("libxkbcommon-x11-0"));
        assert!(mensaje.contains("libxcb-xkb1"));
        assert!(mensaje.contains("libxcursor1"));
        assert!(mensaje.contains("sudo apt install libxkbcommon-x11-0 libxcb-xkb1 libxcursor1"));
    }

    #[test]
    fn con_una_sola_biblioteca_faltante_solo_cita_esa() {
        let mensaje = diagnosticar_bibliotecas_faltantes(&[("libxcursor.so.1", "libxcursor1")])
            .expect_err("debe devolver error con una biblioteca faltante");
        assert!(mensaje.contains("libxcursor.so.1"));
        assert!(mensaje.contains("sudo apt install libxcursor1"));
        assert!(!mensaje.contains("libxkbcommon-x11-0"));
        assert!(!mensaje.contains("libxcb-xkb1"));
    }
}
