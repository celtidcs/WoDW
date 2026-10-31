//! El bloqueo de memoria llega de verdad al Worker.
//!
//! Las barreras de `barreras_memoria_bloqueada*.rs` prueban el asignador con su política fijada a
//! mano; estas vigilan el cableado: qué argumentos pasa el Maestro, qué política deduce el Worker
//! de ellos y, con el Worker real, que un bloque que no se puede bloquear lo termina con su código.

use std::path::PathBuf;
use wodw::configuracion::ConfiguracionWorker;
use wodw::maestro::ProcesadorSubworker;
use wodw::seguridad::memoria_bloqueada::{AlAgotarCuota, PoliticaBloqueo};
use wodw::worker::{politica_bloqueo_worker, ARGUMENTO_SIN_BLOQUEO_MEMORIA};

const MIB: u64 = 1024 * 1024;

fn procesador(cfg: ConfiguracionWorker) -> ProcesadorSubworker {
    ProcesadorSubworker::nuevo(PathBuf::from(env!("CARGO_BIN_EXE_wodw-worker")), cfg).unwrap()
}

#[test]
fn el_maestro_solo_pasa_el_argumento_si_se_desactiva() {
    let por_defecto = procesador(ConfiguracionWorker::default());
    assert!(!por_defecto
        .argumentos()
        .contains(&ARGUMENTO_SIN_BLOQUEO_MEMORIA));
    let activado = por_defecto.clone().con_bloqueo_memoria(true);
    assert!(!activado
        .argumentos()
        .contains(&ARGUMENTO_SIN_BLOQUEO_MEMORIA));
    let desactivado = por_defecto.con_bloqueo_memoria(false);
    assert!(desactivado
        .argumentos()
        .contains(&ARGUMENTO_SIN_BLOQUEO_MEMORIA));
}

#[test]
fn el_worker_bloquea_salvo_el_argumento_y_termina_si_no_puede() {
    let base = vec!["wodw-worker".to_string(), "--modo-worker".to_string()];
    assert_eq!(
        politica_bloqueo_worker(&base, 2048 * MIB),
        PoliticaBloqueo {
            activo: true,
            tope_bytes: 2048 * MIB,
            al_agotar: AlAgotarCuota::Terminar,
        }
    );
    let mut sin = base.clone();
    sin.push(ARGUMENTO_SIN_BLOQUEO_MEMORIA.to_string());
    let politica = politica_bloqueo_worker(&sin, 128 * MIB);
    assert!(!politica.activo);
    assert_eq!(politica.tope_bytes, 128 * MIB);
    assert_eq!(politica.al_agotar, AlAgotarCuota::Terminar);
}

#[cfg(windows)]
mod windows {
    use super::{procesador, MIB};
    use std::path::Path;
    use wodw::configuracion::ConfiguracionWorker;
    use wodw::error::ErrorApp;
    use wodw::ipc::mensajes::{FamiliaMedio, OrdenWorker};
    use wodw::ipc::CanalIpc;
    use wodw::seguridad::memoria_bloqueada::CODIGO_MEMORIA_NO_BLOQUEABLE;
    use wodw::worker::sandbox::appcontainer;
    use wodw::worker::sandbox::windows::JobObjectGuardian;

    /// Memoria del Worker (Job Object y tope de su cuota): 256 MiB.
    const MEMORIA_WORKER: u64 = 256 * MIB;
    /// Medio de 200 MiB: cabe en el Job (unos 8 MiB del arranque + ~208 MiB del bloque que lo
    /// recibe < 256 MiB), pero bloquearlo exige subir la cuota del arranque (~64 MiB) en ~208 MiB,
    /// por encima del tope de 256 MiB. Con el bloqueo activo, el Worker termina con el código 4
    /// al recibirlo; sin bloqueo, no por esa causa.
    const MEDIO: usize = 200 * 1024 * 1024;
    /// Plazo para que el Worker termine tras recibir el medio.
    const PLAZO_MS: u32 = 30_000;

    /// Lanza el Worker real en su AppContainer y su Job, con los argumentos exactos que le pasa
    /// el Maestro, le envía el medio y devuelve su código de salida (`None` si sigue vivo).
    /// El Worker muere mientras se le escribe, así que el error de escritura se ignora: lo que
    /// cuenta es su código de salida.
    fn codigo_de_salida(bloquear: bool) -> Option<u32> {
        let cfg = ConfiguracionWorker {
            memoria_maxima_worker_bytes: MEMORIA_WORKER,
            ..ConfiguracionWorker::default()
        };
        let p = procesador(cfg.clone()).con_bloqueo_memoria(bloquear);
        let job = JobObjectGuardian::nuevo(MEMORIA_WORKER).unwrap();
        let ejecutable = Path::new(env!("CARGO_BIN_EXE_wodw-worker"));
        let mut hijo = appcontainer::lanzar(ejecutable, &p.argumentos(), &job).unwrap();
        let (entrada, salida) = (hijo.tomar_entrada().unwrap(), hijo.tomar_salida().unwrap());
        let orden = OrdenWorker::AbrirMedio {
            id_tarea: 1,
            familia: FamiliaMedio::Video,
            datos_crudos: vec![0u8; MEDIO],
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let mut canal = CanalIpc::con_limites(
                tokio::fs::File::from_std(salida),
                tokio::fs::File::from_std(entrada),
                cfg.limite_mensaje_ipc_bytes,
                cfg.limite_orden_ipc_bytes,
            );
            let _ = canal.enviar(&orden).await;
        });
        let codigo = hijo.esperar(PLAZO_MS);
        hijo.destruir();
        codigo
    }

    #[test]
    fn el_worker_real_termina_con_su_codigo_si_no_puede_bloquear() {
        assert_eq!(
            codigo_de_salida(true),
            Some(CODIGO_MEMORIA_NO_BLOQUEABLE),
            "con el bloqueo activo"
        );
        // Control: el mismo medio con el bloqueo desactivado no termina por esa causa.
        assert_ne!(
            codigo_de_salida(false),
            Some(CODIGO_MEMORIA_NO_BLOQUEABLE),
            "sin bloqueo"
        );
    }

    #[test]
    fn el_maestro_ve_la_causa_cuando_el_worker_no_puede_bloquear() {
        // El Worker muere mientras recibe el medio: la escritura falla con la tubería rota, y el
        // Maestro debe informar de su estado de salida (la causa), no del error de la tubería.
        let cfg = ConfiguracionWorker {
            memoria_maxima_worker_bytes: MEMORIA_WORKER,
            ..ConfiguracionWorker::default()
        };
        let p = procesador(cfg);
        let orden = OrdenWorker::AbrirMedio {
            id_tarea: 1,
            familia: FamiliaMedio::Video,
            datos_crudos: vec![0u8; MEDIO],
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        match rt.block_on(p.procesar(&orden)) {
            Err(ErrorApp::WorkerTerminado { detalle, .. }) => assert!(
                detalle.contains("no pudo bloquear su memoria"),
                "causa equivocada: {detalle}"
            ),
            otro => panic!("se esperaba la caída del Worker con su causa: {otro:?}"),
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::procesador;
    use seccompiler::{apply_filter, BpfProgram, SeccompAction, SeccompFilter, TargetArch};
    use std::collections::BTreeMap;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use wodw::configuracion::ConfiguracionWorker;
    use wodw::seguridad::memoria_bloqueada::CODIGO_MEMORIA_NO_BLOQUEABLE;

    /// Filtro de prueba: `mlockall` devuelve `ENOMEM`; todo lo demás se permite. Se compila en
    /// el padre (compilarlo asigna memoria, y tras `fork` no se debe asignar).
    fn filtro_mlockall_falla() -> BpfProgram {
        let reglas = BTreeMap::from([(libc::SYS_mlockall, Vec::new())]);
        let filtro = SeccompFilter::new(
            reglas,
            SeccompAction::Allow,
            SeccompAction::Errno(libc::ENOMEM as u32),
            TargetArch::try_from(std::env::consts::ARCH).unwrap(),
        )
        .unwrap();
        BpfProgram::try_from(filtro).unwrap()
    }

    /// Lanza el Worker real con los argumentos del Maestro y, si `filtro`, con `mlockall`
    /// forzado a fallar (el filtro se hereda por `execve`). Sin entrada: si sobrevive al
    /// arranque, lee fin de archivo y termina. Devuelve su código de salida.
    fn codigo_de_salida(filtro: Option<BpfProgram>) -> Option<i32> {
        let p = procesador(ConfiguracionWorker::default());
        let mut orden = Command::new(env!("CARGO_BIN_EXE_wodw-worker"));
        orden
            .args(p.argumentos())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(programa) = filtro {
            // SAFETY: tras `fork` solo se hacen llamadas al sistema sin asignar memoria.
            unsafe {
                orden.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    apply_filter(&programa).map_err(|_| std::io::Error::other("seccomp"))
                });
            }
        }
        orden.status().unwrap().code()
    }

    /// Con `RLIMIT_MEMLOCK` infinito el Worker decide bloquear y llama a `mlockall`; si falla
    /// (aquí, forzado), su política le hace terminar con su código. Control: sin el filtro,
    /// `mlockall` funciona y no da ese código. Necesita el límite infinito, como la otra prueba
    /// de Linux (`sudo prlimit --memlock=unlimited:unlimited --pid $$` antes de `cargo test`).
    #[test]
    #[ignore = "necesita RLIMIT_MEMLOCK infinito (ver la documentación de la prueba)"]
    fn un_mlockall_fallido_termina_al_worker_con_su_codigo() {
        assert_eq!(
            codigo_de_salida(Some(filtro_mlockall_falla())),
            Some(CODIGO_MEMORIA_NO_BLOQUEABLE as i32),
            "con mlockall fallido"
        );
        assert_ne!(
            codigo_de_salida(None),
            Some(CODIGO_MEMORIA_NO_BLOQUEABLE as i32),
            "control: sin el filtro"
        );
    }
}
