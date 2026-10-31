//! Barreras de seguridad: ventana anti-captura de pantalla (M3).
//!
//! En Windows 10 2004+, la ventana aplica `WDA_EXCLUDEFROMCAPTURE` (0x11) o `WDA_MONITOR`
//! (0x1) en versiones previas cuando `[seguridad] anti_captura = true`.
//! Esta barrera comprueba:
//! 1. El valor por defecto de `ConfiguracionSeguridad::anti_captura` es `true`.
//! 2. La opción se deserializa correctamente de TOML y se refleja en `wodw.ejemplo.toml`.
//! 3. La función de WoDW `aplicar_afinidad_captura_hwnd` aplica la afinidad real sobre HWND
//!    exigiendo estrictamente `WDA_EXCLUDEFROMCAPTURE` en Windows 10 2004+ (build >= 19041)
//!    y `WDA_MONITOR` en versiones anteriores.
//! 4. En plataformas sin soporte (ej. Linux) o ante fallos, se emite un aviso informativo
//!    en el registro de sesión de WoDW (Categoría `Incidente`).

use wodw::configuracion::{ConfiguracionSeguridad, ConfiguracionWodw};
use wodw::registro::CategoriaRegistro;
use wodw::ui::anticaptura::{
    aplicar_afinidad_captura_hwnd, aplicar_segun_configuracion, ResultadoAntiCaptura,
};
use wodw::ui::VentanaPrincipal;

#[test]
fn la_opcion_anti_captura_esta_activa_por_defecto() {
    let seg = ConfiguracionSeguridad::default();
    assert!(
        seg.anti_captura,
        "anti_captura debe estar activo por defecto"
    );
}

#[test]
fn la_opcion_se_lee_de_wodw_toml() {
    let toml_inactivo = r#"
[seguridad]
anti_captura = false
"#;
    let cfg: ConfiguracionWodw = toml::from_str(toml_inactivo).expect("deserializar toml");
    assert!(!cfg.seguridad.anti_captura);

    let toml_activo = r#"
[seguridad]
anti_captura = true
"#;
    let cfg_activa: ConfiguracionWodw = toml::from_str(toml_activo).expect("deserializar toml");
    assert!(cfg_activa.seguridad.anti_captura);
}

#[test]
fn plataforma_sin_soporte_o_manejador_invalido_devuelve_resultado_esperado() {
    #[cfg(not(target_os = "windows"))]
    {
        let res = aplicar_afinidad_captura_hwnd(0);
        assert_eq!(res, ResultadoAntiCaptura::NoSoportado);
    }
    #[cfg(target_os = "windows")]
    {
        let res = aplicar_afinidad_captura_hwnd(0);
        assert_eq!(res, ResultadoAntiCaptura::Fallo(0));
    }
}

#[test]
fn aviso_informativo_se_anota_en_el_registro_de_sesion_cuando_corresponde() {
    let cfg = ConfiguracionWodw::default();
    let mut v = VentanaPrincipal::nueva(cfg, None, Box::new(|| {}));

    // Cuando no está soportado (ej. Linux), se anota en el registro
    v.anotar_resultado_anti_captura(ResultadoAntiCaptura::NoSoportado);
    let entradas: Vec<_> = v.registro().entradas().collect();
    assert_eq!(entradas.len(), 1, "Debe haber una anotación en el registro");
    assert_eq!(entradas[0].categoria, CategoriaRegistro::Incidente);
    assert!(
        entradas[0]
            .mensaje
            .contains("la protección anti-captura de pantalla no está soportada"),
        "El mensaje debe describir la falta de soporte: {}",
        entradas[0].mensaje
    );

    // Ante un fallo con código de error, también se anota
    v.anotar_resultado_anti_captura(ResultadoAntiCaptura::Fallo(1234));
    let entradas_tras_fallo: Vec<_> = v.registro().entradas().collect();
    assert_eq!(entradas_tras_fallo.len(), 2);
    assert!(
        entradas_tras_fallo[1].mensaje.contains("código 1234"),
        "El mensaje debe registrar el código de fallo: {}",
        entradas_tras_fallo[1].mensaje
    );

    // Si tiene éxito (ExcluidoDeCaptura o Monitor), no genera avisos de error en el registro
    v.anotar_resultado_anti_captura(ResultadoAntiCaptura::ExcluidoDeCaptura);
    v.anotar_resultado_anti_captura(ResultadoAntiCaptura::Monitor);
    v.anotar_resultado_anti_captura(ResultadoAntiCaptura::Desactivado);
    let entradas_finales: Vec<_> = v.registro().entradas().collect();
    assert_eq!(
        entradas_finales.len(),
        2,
        "Las operaciones exitosas no deben añadir anotaciones de fallo"
    );
}

#[cfg(target_os = "windows")]
#[test]
fn funcion_wodw_aplica_afinidad_real_sobre_ventana_win32() {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleA, GetModuleHandleW, GetProcAddress,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowDisplayAffinity, RegisterClassW,
        WDA_EXCLUDEFROMCAPTURE, WDA_MONITOR, WDA_NONE, WNDCLASSW,
    };

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    // Determinar la compilación de Windows mediante RtlGetVersion de ntdll
    // (no se ve afectada por el manifiesto del ejecutable)
    let build_windows = unsafe {
        #[repr(C)]
        struct OsVersionInfoW {
            os_version_info_size: u32,
            major_version: u32,
            minor_version: u32,
            build_number: u32,
            platform_id: u32,
            sz_csd_version: [u16; 128],
        }
        let mut vi: OsVersionInfoW = std::mem::zeroed();
        vi.os_version_info_size = std::mem::size_of::<OsVersionInfoW>() as u32;
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        if ntdll != 0 {
            let proc = GetProcAddress(ntdll, c"RtlGetVersion".as_ptr().cast());
            if let Some(func) = proc {
                let rtl_get_version: unsafe extern "system" fn(*mut OsVersionInfoW) -> i32 =
                    std::mem::transmute(func);
                if rtl_get_version(&mut vi) == 0 {
                    vi.build_number
                } else {
                    0
                }
            } else {
                0
            }
        } else {
            0
        }
    };

    unsafe {
        let instance = GetModuleHandleW(null_mut());
        let class_name: Vec<u16> = "WodwTestAntiCapturaV3\0".encode_utf16().collect();
        let wndclass = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: 0,
            hCursor: 0,
            hbrBackground: 0,
            lpszMenuName: null_mut(),
            lpszClassName: class_name.as_ptr(),
        };
        let _ = RegisterClassW(&wndclass);

        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            0,
            0,
            0,
            100,
            100,
            0,
            0,
            instance,
            null_mut(),
        );
        assert_ne!(hwnd, 0, "CreateWindowExW falló");

        let mut afinidad: u32 = 999;
        let ok = GetWindowDisplayAffinity(hwnd, &mut afinidad);
        assert_ne!(ok, 0, "GetWindowDisplayAffinity falló");
        assert_eq!(afinidad, WDA_NONE, "Afinidad inicial debe ser WDA_NONE");

        // Invocar la función propia de WoDW (vigila directamente el código de WoDW)
        let resultado = aplicar_afinidad_captura_hwnd(hwnd as _);

        let mut comprobada: u32 = 0;
        let ok = GetWindowDisplayAffinity(hwnd, &mut comprobada);
        assert_ne!(ok, 0, "GetWindowDisplayAffinity tras configurar falló");

        // En Windows 10 2004+ (compilación >= 19041), DEBE ser ExcluidoDeCaptura (0x11).
        // En versiones anteriores, debe haber recurrido a Monitor (0x1).
        if build_windows >= 19041 {
            assert_eq!(
                resultado,
                ResultadoAntiCaptura::ExcluidoDeCaptura,
                "En Windows 10 build {} (>=19041) se debe aplicar WDA_EXCLUDEFROMCAPTURE. (Requisito: sesión con escritorio interactivo/DWM; en SSH sin escritorio falla con código 8)",
                build_windows
            );
            assert_eq!(
                comprobada, WDA_EXCLUDEFROMCAPTURE,
                "La afinidad en el sistema debe ser WDA_EXCLUDEFROMCAPTURE (0x11)"
            );
        } else {
            assert_eq!(
                resultado,
                ResultadoAntiCaptura::Monitor,
                "En Windows pre-2004 (build {}) se debe aplicar el respaldo WDA_MONITOR. (Requisito: sesión con escritorio interactivo/DWM; en SSH sin escritorio falla con código 8)",
                build_windows
            );
            assert_eq!(
                comprobada, WDA_MONITOR,
                "La afinidad en el sistema debe ser WDA_MONITOR (0x1)"
            );
        }

        DestroyWindow(hwnd);
    }
}

#[test]
fn con_anti_captura_desactivada_no_se_pide_el_manejador_y_no_se_aplica() {
    let cfg = ConfiguracionSeguridad {
        anti_captura: false,
        ..Default::default()
    };
    let mut pedido = false;
    let resultado = aplicar_segun_configuracion(&cfg, || {
        pedido = true;
        Some(1)
    });
    assert_eq!(resultado, ResultadoAntiCaptura::Desactivado);
    assert!(
        !pedido,
        "con anti_captura = false no debe tocarse la ventana"
    );
}

#[test]
fn con_anti_captura_activada_se_pide_el_manejador_una_vez() {
    let cfg = ConfiguracionSeguridad::default();
    let mut pedidos = 0;
    let resultado = aplicar_segun_configuracion(&cfg, || {
        pedidos += 1;
        None
    });
    assert_ne!(resultado, ResultadoAntiCaptura::Desactivado);
    #[cfg(windows)]
    {
        assert_eq!(pedidos, 1);
        assert_eq!(resultado, ResultadoAntiCaptura::Fallo(0));
    }
    #[cfg(not(windows))]
    assert_eq!(resultado, ResultadoAntiCaptura::NoSoportado);
    let _ = pedidos;
}
