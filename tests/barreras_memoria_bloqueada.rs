//! La memoria del proceso no puede acabar en el archivo de intercambio.
//!
//! Este binario de pruebas declara el mismo asignador global que los dos ejecutables
//! (`AsignadorSinVolcado`) y comprueba el **estado real** de la memoria, no la llamada:
//! en Windows con `QueryWorkingSetEx` (bit `Locked`), en Linux con `VmLck` de
//! `/proc/self/status`. Otra barrera vigila que los dos ejecutables sigan declarando ese
//! asignador, para que nadie lo quite en silencio.

use wodw::seguridad::memoria_bloqueada::{
    analizar_intercambio, decidir_bloqueo_linux, es_dispositivo_zram, AvisoBloqueo, DecisionLinux,
    Intercambio,
};
use wodw::seguridad::sin_volcados::AsignadorSinVolcado;

#[global_allocator]
static ASIGNADOR: AsignadorSinVolcado = AsignadorSinVolcado;

const MIB: usize = 1024 * 1024;
/// Declaración exacta del asignador global en los dos ejecutables.
const DECLARACION: &str =
    "#[global_allocator]\nstatic ASIGNADOR: AsignadorSinVolcado = AsignadorSinVolcado;";

#[test]
fn los_dos_ejecutables_declaran_el_asignador_protegido() {
    for ruta in ["src/main.rs", "src/bin/wodw-worker.rs"] {
        let texto = std::fs::read_to_string(format!("{}/{ruta}", env!("CARGO_MANIFEST_DIR")))
            .unwrap()
            .replace("\r\n", "\n");
        assert!(
            texto.contains(DECLARACION),
            "{ruta} no declara AsignadorSinVolcado como asignador global"
        );
    }
}

/// Llamada exacta con la que el Maestro aplica la configuración del bloqueo.
const APLICACION_MAESTRO: &str = "memoria_bloqueada::aplicar_en_maestro(\n        cfg.seguridad.bloquear_memoria,\n        cfg.seguridad.tope_memoria_bloqueada_mib,\n    );";

#[test]
fn el_maestro_aplica_la_configuracion_antes_de_abrir_la_sesion() {
    // No prueba el comportamiento (el aviso solo se ve en la ventana): impide quitar la llamada
    // o cambiar sus valores en silencio, y que se mueva detrás de la sesión.
    let texto = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs"))
        .unwrap()
        .replace("\r\n", "\n");
    let aplicacion = texto
        .find(APLICACION_MAESTRO)
        .expect("main.rs no aplica la configuración del bloqueo de memoria");
    let sesion = texto
        .find("iniciar_sesion(")
        .expect("main.rs sin iniciar_sesion");
    assert!(
        aplicacion < sesion,
        "el bloqueo se aplica después de abrir la sesión"
    );
}

#[test]
fn solo_un_fallo_real_hace_terminar_al_worker() {
    assert_eq!(
        AvisoBloqueo::LinuxFallo { errno: 12 }.codigo_fallo(),
        Some(12)
    );
    assert_eq!(
        AvisoBloqueo::Degradado {
            codigo_error: 1453,
            tope_mib: 1
        }
        .codigo_fallo(),
        Some(1453)
    );
    // Un límite corto no es un fallo: no se intentó y lo avisa el Maestro.
    assert_eq!(
        AvisoBloqueo::LinuxSinBloqueo {
            limite_bytes: Some(8 * MIB as u64),
            intercambio: Intercambio::EnDisco
        }
        .codigo_fallo(),
        None
    );
}

#[test]
fn el_intercambio_se_clasifica_del_lado_seguro() {
    let cabecera = "Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n";
    let zram = |ruta: &str| ruta.starts_with("/dev/zram");
    let casos = [
        (cabecera.to_string(), Intercambio::Ninguno),
        (String::new(), Intercambio::Ninguno),
        (
            format!("{cabecera}/dev/sda2                               partition\t1702908\t\t0\t\t-2\n"),
            Intercambio::EnDisco,
        ),
        (
            format!("{cabecera}/swap.img                               file\t\t1702908\t\t0\t\t-2\n"),
            Intercambio::EnDisco,
        ),
        (
            format!("{cabecera}/dev/zram0                              partition\t4000000\t\t0\t\t100\n"),
            Intercambio::SoloZram,
        ),
        (
            format!(
                "{cabecera}/dev/zram0                              partition\t4000000\t\t0\t\t100\n\
                 /swapfile                               file\t\t1000\t\t0\t\t-2\n"
            ),
            Intercambio::EnDisco,
        ),
    ];
    for (texto, esperado) in casos {
        assert_eq!(analizar_intercambio(&texto, zram), esperado, "{texto:?}");
    }
    // Una zona con nombre de zram que el sistema no confirma como zram cuenta como disco.
    let falso_zram = format!("{cabecera}/dev/zram0  partition 10 0 1\n");
    assert_eq!(
        analizar_intercambio(&falso_zram, |_| false),
        Intercambio::EnDisco
    );
}

#[test]
fn solo_un_dispositivo_zram_confirmado_por_el_nucleo_cuenta_como_zram() {
    // (ruta en /proc/swaps, ¿existe /sys/block/<nombre>?, esperado)
    let casos = [
        ("/dev/zram0", true, true),
        ("/dev/zram12", true, true),
        ("/dev/zram0", false, false),
        ("/var/zram0", true, false),
        ("/dev/disk/zram0", true, false),
        ("/dev/zram", true, false),
        ("/dev/zramx", true, false),
        ("/dev/zram0x", true, false),
        ("/dev/sda2", true, false),
        ("/swapfile", true, false),
        ("zram0", true, false),
    ];
    for (ruta, existe, esperado) in casos {
        let consultado = std::cell::RefCell::new(None);
        let resultado = es_dispositivo_zram(ruta, |nombre| {
            *consultado.borrow_mut() = Some(nombre.to_string());
            existe
        });
        assert_eq!(resultado, esperado, "{ruta} (existe: {existe})");
        if esperado {
            // Lo que se consulta en /sys/block es el nombre del dispositivo, no la ruta.
            assert_eq!(
                consultado.borrow().as_deref(),
                ruta.strip_prefix("/dev/"),
                "{ruta}"
            );
        }
    }
}

#[test]
fn en_linux_solo_se_bloquea_si_el_limite_alcanza_para_todo() {
    const DOS_GIB: u64 = 2048 * MIB as u64;
    let casos = [
        (None, None, DecisionLinux::Bloquear),
        (None, Some(DOS_GIB), DecisionLinux::Bloquear),
        (Some(DOS_GIB), Some(DOS_GIB), DecisionLinux::Bloquear),
        (Some(DOS_GIB + 1), Some(DOS_GIB), DecisionLinux::Bloquear),
        (Some(DOS_GIB - 1), Some(DOS_GIB), DecisionLinux::NoBloquear),
        (
            Some(8 * MIB as u64),
            Some(DOS_GIB),
            DecisionLinux::NoBloquear,
        ),
        // Sin tope de memoria (el Maestro), solo con límite infinito.
        (Some(u64::MAX - 1), None, DecisionLinux::NoBloquear),
    ];
    for (limite, tope, esperado) in casos {
        assert_eq!(
            decidir_bloqueo_linux(limite, tope),
            esperado,
            "límite {limite:?}, tope {tope:?}"
        );
    }
}

#[test]
fn solo_el_intercambio_en_disco_hace_incidente() {
    let aviso = |intercambio| AvisoBloqueo::LinuxSinBloqueo {
        limite_bytes: Some(8 * MIB as u64),
        intercambio,
    };
    assert!(aviso(Intercambio::EnDisco).es_incidente());
    assert!(!aviso(Intercambio::Ninguno).es_incidente());
    assert!(!aviso(Intercambio::SoloZram).es_incidente());
    assert!(AvisoBloqueo::LinuxFallo { errno: 12 }.es_incidente());
    assert!(AvisoBloqueo::Degradado {
        codigo_error: 1453,
        tope_mib: 2048
    }
    .es_incidente());
}

#[cfg(windows)]
mod windows {
    use super::MIB;

    /// Mayor que un bloque del asignador (8 MiB): obliga a pedir un bloque propio.
    const GRANDE: usize = 20 * MIB;
    use windows_sys::Win32::System::Memory::{
        VirtualAlloc, VirtualFree, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// Bit `Locked` de `PSAPI_WORKING_SET_EX_BLOCK` (bits: 0 Valid, 1-3 ShareCount,
    /// 4-14 Win32Protection, 15 Shared, 16-21 Node, 22 Locked).
    const BIT_BLOQUEADA: u32 = 22;

    /// Estado real de la página que contiene `p`: `true` si está bloqueada.
    fn bloqueada(p: *const u8) -> bool {
        // SAFETY: estructura de salida válida con su tamaño exacto; `p` es una dirección del
        // propio proceso (la consulta no la desreferencia).
        unsafe {
            let mut info = PSAPI_WORKING_SET_EX_INFORMATION {
                VirtualAddress: p as *mut _,
                VirtualAttributes: std::mem::zeroed(),
            };
            let ok = K32QueryWorkingSetEx(
                GetCurrentProcess(),
                (&mut info as *mut PSAPI_WORKING_SET_EX_INFORMATION).cast(),
                std::mem::size_of::<PSAPI_WORKING_SET_EX_INFORMATION>() as u32,
            );
            assert_ne!(ok, 0, "QueryWorkingSetEx falló");
            (info.VirtualAttributes.Flags >> BIT_BLOQUEADA) & 1 == 1
        }
    }

    #[test]
    fn la_consulta_distingue_una_pagina_sin_bloquear() {
        // Calibración: memoria del sistema que no pasa por el asignador, tocada para que
        // esté residente, NO debe salir bloqueada.
        // SAFETY: región nueva de una página, escrita y liberada aquí mismo.
        unsafe {
            let p = VirtualAlloc(
                std::ptr::null(),
                4096,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
            .cast::<u8>();
            assert!(!p.is_null());
            p.write_volatile(1);
            assert!(
                !bloqueada(p),
                "la consulta da bloqueada una página que no lo está"
            );
            VirtualFree(p.cast(), 0, MEM_RELEASE);
        }
    }

    #[test]
    fn una_asignacion_pequena_y_una_grande_quedan_bloqueadas() {
        let pequena = Box::new([7u8; 24]);
        let grande = vec![1u8; GRANDE];
        assert!(
            bloqueada(pequena.as_ptr()),
            "asignación pequeña sin bloquear"
        );
        assert!(
            bloqueada(grande.as_ptr()),
            "principio de la grande sin bloquear"
        );
        assert!(
            bloqueada(grande[GRANDE - 1..].as_ptr()),
            "final de la grande sin bloquear"
        );
        // Un texto que crece por realojos sigue bloqueado tras cada uno.
        let mut texto = String::new();
        for _ in 0..(3 * MIB / 64) {
            texto.push_str("contenido sensible de una página, 64 bytes de largo exactos..\n");
        }
        assert!(bloqueada(texto.as_ptr()), "texto realojado sin bloquear");
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::MIB;
    use wodw::seguridad::memoria_bloqueada::linux::bloquear_proceso;
    use wodw::seguridad::memoria_bloqueada::{aplicar_en_maestro, tomar_aviso, AvisoBloqueo};

    /// Variable con la que el padre pide al hijo ejecutar la sonda.
    const VARIABLE: &str = "WODW_PRUEBA_MEMLOCK";
    const MEMLOCK_CORTO: u64 = 64 * 1024;
    /// Memoria pedida **después** de intentar el bloqueo. Por encima del umbral máximo de
    /// `mmap` de glibc (32 MiB en 64 bits, `mallopt(3)`), para que tenga zona propia en
    /// `/proc/self/smaps` y no se mezcle con zonas que ya existían al bloquear.
    const SONDA_POSTERIOR: usize = 64 * MIB;
    /// Tope del Maestro en la prueba de su aviso, en MiB (el valor por defecto).
    const TOPE_MAESTRO_MIB: u64 = 2048;

    /// `VmLck` de `/proc/self/status`, en kB.
    fn vm_lck_kb() -> u64 {
        std::fs::read_to_string("/proc/self/status")
            .unwrap()
            .lines()
            .find_map(|l| l.strip_prefix("VmLck:"))
            .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
            .unwrap()
    }

    /// `true` si la zona de `/proc/self/smaps` que contiene `p` está bloqueada (`lo` en
    /// `VmFlags`, `proc(5)`). Mira la memoria pedida, no el total de `VmLck`, que ya incluye lo
    /// bloqueado antes por `MCL_CURRENT`. Falla si no encuentra la zona.
    fn zona_bloqueada(p: *const u8) -> bool {
        let direccion = p as usize;
        let smaps = std::fs::read_to_string("/proc/self/smaps").unwrap();
        let mut dentro = false;
        for linea in smaps.lines() {
            if let Some(banderas) = linea.strip_prefix("VmFlags:") {
                if dentro {
                    return banderas.split_whitespace().any(|b| b == "lo");
                }
                continue;
            }
            let Some((inicio, fin)) = linea
                .split_whitespace()
                .next()
                .and_then(|r| r.split_once('-'))
            else {
                continue;
            };
            if let (Ok(inicio), Ok(fin)) = (
                usize::from_str_radix(inicio, 16),
                usize::from_str_radix(fin, 16),
            ) {
                dentro = (inicio..fin).contains(&direccion);
            }
        }
        panic!("ninguna zona de /proc/self/smaps contiene {direccion:#x}");
    }

    /// Sonda del hijo: con el límite corto, no se bloquea y se avisa.
    #[test]
    fn hijo_limite_corto() {
        if std::env::var(VARIABLE).as_deref() != Ok("corto") {
            return;
        }
        let corto = libc::rlimit {
            rlim_cur: MEMLOCK_CORTO,
            rlim_max: MEMLOCK_CORTO,
        };
        // SAFETY: estructura válida; solo baja el límite de este proceso hijo.
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_MEMLOCK, &corto) }, 0);
        let aviso = bloquear_proceso(Some(2048 * MIB as u64));
        assert!(
            matches!(
                aviso,
                Some(AvisoBloqueo::LinuxSinBloqueo {
                    limite_bytes: Some(MEMLOCK_CORTO),
                    ..
                })
            ),
            "aviso inesperado: {aviso:?}"
        );
        assert_eq!(vm_lck_kb(), 0, "se bloqueó memoria con el límite corto");
        let datos = vec![3u8; SONDA_POSTERIOR];
        assert_eq!(
            datos[SONDA_POSTERIOR - 1],
            3,
            "el proceso debe seguir funcionando"
        );
        // Control de la consulta de smaps: sin bloqueo, la misma memoria no sale bloqueada.
        assert!(
            !zona_bloqueada(datos.as_ptr()),
            "zona bloqueada sin bloqueo"
        );
    }

    fn lanzar_hijo(prueba: &str, valor: &str) -> std::process::ExitStatus {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([prueba, "--exact", "--test-threads=1", "--nocapture"])
            .env(VARIABLE, valor)
            .status()
            .unwrap()
    }

    #[test]
    fn con_el_limite_corto_no_se_bloquea_y_el_proceso_sigue() {
        assert!(lanzar_hijo("linux::hijo_limite_corto", "corto").success());
    }

    /// Sonda del hijo: con el límite infinito, toda la memoria queda bloqueada.
    #[test]
    fn hijo_limite_infinito() {
        if std::env::var(VARIABLE).as_deref() != Ok("infinito") {
            return;
        }
        let infinito = libc::rlimit {
            rlim_cur: libc::RLIM_INFINITY,
            rlim_max: libc::RLIM_INFINITY,
        };
        // SAFETY: estructura válida; sube el límite blando de este hijo hasta el duro.
        assert_eq!(
            unsafe { libc::setrlimit(libc::RLIMIT_MEMLOCK, &infinito) },
            0
        );
        assert_eq!(bloquear_proceso(None), None, "debía quedar bloqueado");
        // La memoria de la sesión se pide después de bloquear: eso es lo que vigila MCL_FUTURE.
        let datos = vec![5u8; SONDA_POSTERIOR];
        assert!(
            zona_bloqueada(datos.as_ptr()),
            "la memoria pedida después de mlockall no quedó bloqueada"
        );
        assert!(
            vm_lck_kb() >= (SONDA_POSTERIOR / 1024) as u64,
            "VmLck {} kB < lo asignado",
            vm_lck_kb()
        );
        assert_eq!(datos[0], 5);
    }

    /// Sonda del hijo: el Maestro, con el límite corto de un Ubuntu normal, guarda el aviso para
    /// la ventana con el límite medido.
    #[test]
    fn hijo_maestro_limite_corto() {
        if std::env::var(VARIABLE).as_deref() != Ok("maestro") {
            return;
        }
        let corto = libc::rlimit {
            rlim_cur: MEMLOCK_CORTO,
            rlim_max: MEMLOCK_CORTO,
        };
        // SAFETY: estructura válida; solo baja el límite de este proceso hijo.
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_MEMLOCK, &corto) }, 0);
        aplicar_en_maestro(true, TOPE_MAESTRO_MIB);
        let aviso = tomar_aviso();
        assert!(
            matches!(
                aviso,
                Some(AvisoBloqueo::LinuxSinBloqueo {
                    limite_bytes: Some(MEMLOCK_CORTO),
                    ..
                })
            ),
            "aviso inesperado: {aviso:?}"
        );
        assert_eq!(vm_lck_kb(), 0, "se bloqueó memoria con el límite corto");
    }

    #[test]
    fn el_maestro_sin_limite_suficiente_avisa_con_el_limite_medido() {
        assert!(lanzar_hijo("linux::hijo_maestro_limite_corto", "maestro").success());
    }

    /// Necesita poder subir `RLIMIT_MEMLOCK` a infinito (por ejemplo,
    /// `sudo prlimit --memlock=unlimited:unlimited --pid $$` antes de `cargo test`). Un usuario
    /// normal de Ubuntu tiene 8 MiB de límite duro y no puede: por eso no corre por defecto.
    #[test]
    #[ignore = "necesita RLIMIT_MEMLOCK duro infinito (ver la documentación de la prueba)"]
    fn con_el_limite_infinito_toda_la_memoria_queda_bloqueada() {
        assert!(lanzar_hijo("linux::hijo_limite_infinito", "infinito").success());
    }
}
