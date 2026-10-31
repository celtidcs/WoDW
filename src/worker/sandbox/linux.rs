//! Confinamiento del Worker en Linux / Tails OS.
//!
//! Se aplica antes de crear el runtime asíncrono, de modo que todos los hilos
//! posteriores heredan las restricciones:
//! 1. `prctl`: sin volcados ni `ptrace` (`PR_SET_DUMPABLE=0`), sin elevación
//!    (`PR_SET_NO_NEW_PRIVS`) y muerte al morir el Maestro (`PR_SET_PDEATHSIG`).
//! 2. Landlock: deniega todo acceso al sistema de archivos y, con ABI ≥ 4,
//!    `bind`/`connect` TCP. Los descriptores ya abiertos (stdin/stdout) siguen
//!    funcionando.
//! 3. seccomp-BPF: mata el proceso (SIGSYS) si intenta crear sockets, ejecutar
//!    binarios, depurar o leer memoria de otros procesos. La única excepción es
//!    `socketpair(AF_UNIX)`, que Tokio usa al crear el runtime: un par local sin
//!    nombre no alcanza ni la red ni el disco.
//! 4. seccomp-BPF: la creación de procesos (`fork`, `vfork`, `clone` sin
//!    `CLONE_THREAD`, `clone3`) falla con `ENOSYS`. Un hijo no hereda
//!    `PR_SET_PDEATHSIG` y sobreviviría a la autodestrucción del Worker; los
//!    hilos (`clone` con `CLONE_THREAD`) siguen permitidos. La apertura de
//!    archivos (`open`, `openat`, `openat2`) falla con `EACCES`, como ya hace
//!    Landlock, y seguiría fallando si Landlock no estuviera.
//! 5. seccomp-BPF por lista blanca: toda llamada fuera de
//!    [`LLAMADAS_PERMITIDAS`] mata el proceso, y algunas de la lista solo se
//!    permiten con ciertos argumentos (ver `condiciones_de_argumentos`); entre
//!    ellas, nada de memoria ejecutable (W^X).
//!
//! Los filtros se apilan y el núcleo aplica la acción **más restrictiva** de
//! todos ellos (`seccomp(2)`, «Filter return values»): matar gana a devolver un
//! error, y devolver un error gana a permitir. Por eso la lista blanca incluye
//! las llamadas que resuelve el filtro de errores (4); si no, ganaría la muerte.

use crate::error::{ErrorApp, Resultado};
use landlock::{Access, AccessFs, AccessNet, Ruleset, RulesetAttr, RulesetStatus, ABI};
use seccompiler::{
    apply_filter_all_threads, BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp,
    SeccompCondition, SeccompFilter, SeccompRule, TargetArch,
};
use std::collections::BTreeMap;

/// ABI de Landlock solicitada; en núcleos anteriores se aplica lo disponible.
const ABI_LANDLOCK: ABI = ABI::V5;

/// Llamadas al sistema prohibidas al Worker. Cualquiera de ellas indica un
/// intento de escape: el procesamiento de contenido no necesita ninguna.
const LLAMADAS_PROHIBIDAS: &[libc::c_long] = &[
    libc::SYS_socket,
    libc::SYS_connect,
    libc::SYS_bind,
    libc::SYS_listen,
    libc::SYS_accept,
    libc::SYS_accept4,
    libc::SYS_execve,
    libc::SYS_execveat,
    libc::SYS_ptrace,
    libc::SYS_process_vm_readv,
    libc::SYS_process_vm_writev,
];

/// Error devuelto a toda llamada que crearía un proceso. Es `ENOSYS` y no
/// `EPERM` porque `clone3` pasa sus banderas en memoria, donde BPF no puede
/// leerlas: se rechaza entero y glibc, solo ante `ENOSYS`, reintenta con
/// `clone`, cuyas banderas sí se filtran. Así los hilos siguen funcionando.
const ERRNO_CREAR_PROCESO: u32 = libc::ENOSYS as u32;

/// Error devuelto a toda apertura de archivo: el mismo que da Landlock, para que
/// el comportamiento no cambie (el registro de depuración que abre algún
/// decodificador falla en silencio en vez de matar al Worker).
const ERRNO_ABRIR_ARCHIVO: u32 = libc::EACCES as u32;

/// `MADV_GUARD_INSTALL` (Linux 6.13, `include/uapi/asm-generic/mman-common.h`):
/// glibc reciente lo usa para la página de guarda de las pilas de hilo. El crate
/// `libc` usado todavía no lo define.
const MADV_GUARD_INSTALL: u64 = 102;

/// Lista blanca del Worker. Sacada de la ejecución, no de la lectura:
/// `strace -ff` del Worker real procesando todo su repertorio (HTML, nueve
/// formatos de imagen, audio, vídeo y versiones dañadas de cada muestra) y del
/// hijo confinado de `tests/barreras_seccomp_lista.rs` (vida normal de un
/// proceso). Las marcadas «deducida» no se pueden provocar de forma fiable y se
/// justifican con su página del manual. Es política de seguridad, no
/// configuración: no hay opción para ampliarla ni desactivarla.
pub const LLAMADAS_PERMITIDAS: &[libc::c_long] = &[
    // Memoria (las de protección, con condición: ver `condiciones_de_argumentos`).
    libc::SYS_brk,
    libc::SYS_mmap,
    libc::SYS_mprotect,
    libc::SYS_mremap,
    libc::SYS_munmap,
    libc::SYS_madvise,
    // Hilos: creación (los procesos los rechaza el filtro de errores), fin y
    // sincronización.
    libc::SYS_clone,
    libc::SYS_clone3,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_fork,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_vfork,
    libc::SYS_exit,
    libc::SYS_exit_group,
    libc::SYS_futex,
    libc::SYS_set_robust_list,
    libc::SYS_rseq,
    libc::SYS_gettid,
    libc::SYS_sched_getaffinity,
    libc::SYS_sched_yield,
    libc::SYS_prctl,
    // Señales y pila alternativa (desbordamiento de pila de Rust).
    libc::SYS_rt_sigaction,
    libc::SYS_rt_sigprocmask,
    libc::SYS_sigaltstack,
    // Deducida: vuelta de todo manejador de señal (`sigreturn(2)`).
    libc::SYS_rt_sigreturn,
    // Deducida: la inyecta el núcleo al reanudar una espera interrumpida por una
    // señal (`restart_syscall(2)`).
    libc::SYS_restart_syscall,
    // Tiempo. `clock_gettime`, `clock_getres` y `gettimeofday`, deducidas: el
    // vDSO las resuelve sin llamada, pero glibc recurre a la llamada real si el
    // vDSO no está o no sirve para ese reloj (`vdso(7)`).
    libc::SYS_clock_nanosleep,
    libc::SYS_nanosleep,
    libc::SYS_clock_gettime,
    libc::SYS_clock_getres,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_gettimeofday,
    // Entrada y salida por los descriptores heredados (stdin/stdout) y el bucle
    // de eventos de Tokio.
    libc::SYS_read,
    libc::SYS_write,
    libc::SYS_close,
    libc::SYS_fcntl,
    libc::SYS_epoll_create1,
    libc::SYS_epoll_ctl,
    libc::SYS_epoll_wait,
    libc::SYS_eventfd2,
    libc::SYS_socketpair,
    libc::SYS_getrandom,
    // Apertura de archivos: la rechaza el filtro de errores con EACCES.
    #[cfg(target_arch = "x86_64")]
    libc::SYS_open,
    libc::SYS_openat,
    libc::SYS_openat2,
];

/// Aplica todas las restricciones del Worker en Linux.
///
/// # Errors
/// [`ErrorApp::Sandbox`] si alguna restricción no puede aplicarse o si
/// Landlock no está disponible en el núcleo (falla cerrado).
pub fn aplicar_sandbox_worker_linux(memoria_maxima_bytes: u64) -> Resultado<()> {
    limitar_memoria(memoria_maxima_bytes)?;
    aplicar_prctl()?;
    aplicar_landlock()?;
    aplicar_seccomp()?;
    impedir_crear_procesos()?;
    impedir_abrir_archivos()?;
    aplicar_lista_blanca()
}

/// Limita el espacio de direcciones (`RLIMIT_AS`): una reserva por encima falla
/// y el Worker termina, sin afectar al resto del sistema.
fn limitar_memoria(maximo: u64) -> Resultado<()> {
    let limite = libc::rlimit {
        rlim_cur: maximo,
        rlim_max: maximo,
    };
    // SAFETY: puntero a una estructura válida durante la llamada.
    if unsafe { libc::setrlimit(libc::RLIMIT_AS, &limite) } != 0 {
        return Err(ErrorApp::Sandbox("fallo al aplicar RLIMIT_AS".to_string()));
    }
    Ok(())
}

/// Restricciones básicas con `prctl`.
fn aplicar_prctl() -> Resultado<()> {
    let opciones: [(libc::c_int, libc::c_ulong, &str); 3] = [
        (libc::PR_SET_DUMPABLE, 0, "PR_SET_DUMPABLE"),
        (libc::PR_SET_NO_NEW_PRIVS, 1, "PR_SET_NO_NEW_PRIVS"),
        (
            libc::PR_SET_PDEATHSIG,
            libc::SIGKILL as libc::c_ulong,
            "PR_SET_PDEATHSIG",
        ),
    ];
    for (opcion, valor, nombre) in opciones {
        // SAFETY: prctl con estas opciones solo lee argumentos enteros.
        if unsafe { libc::prctl(opcion, valor, 0, 0, 0) } != 0 {
            return Err(ErrorApp::Sandbox(format!("fallo al aplicar {nombre}")));
        }
    }
    Ok(())
}

/// Deniega sistema de archivos y red TCP con Landlock.
fn aplicar_landlock() -> Resultado<()> {
    let error = |e: landlock::RulesetError| ErrorApp::Sandbox(format!("Landlock: {e}"));
    let estado = Ruleset::default()
        .handle_access(AccessFs::from_all(ABI_LANDLOCK))
        .map_err(error)?
        .handle_access(AccessNet::from_all(ABI_LANDLOCK))
        .map_err(error)?
        .create()
        .map_err(error)?
        .restrict_self()
        .map_err(error)?;
    if estado.ruleset == RulesetStatus::NotEnforced {
        return Err(ErrorApp::Sandbox(
            "el núcleo no aplica Landlock; el Worker se niega a procesar contenido".to_string(),
        ));
    }
    Ok(())
}

/// Mata el proceso ante cualquier [`LLAMADAS_PROHIBIDAS`].
fn aplicar_seccomp() -> Resultado<()> {
    let socketpair_no_local = SeccompCondition::new(
        0,
        SeccompCmpArgLen::Dword,
        SeccompCmpOp::Ne,
        libc::AF_UNIX as u64,
    )
    .and_then(|condicion| SeccompRule::new(vec![condicion]))
    .map_err(|e| ErrorApp::Sandbox(format!("regla seccomp de socketpair inválida: {e}")))?;
    let mut reglas: BTreeMap<_, _> = LLAMADAS_PROHIBIDAS
        .iter()
        .map(|&llamada| (llamada, Vec::new()))
        .collect();
    reglas.insert(libc::SYS_socketpair, vec![socketpair_no_local]);
    instalar_filtro(reglas, SeccompAction::KillProcess)
}

/// Hace fallar toda creación de procesos sin impedir la de hilos.
fn impedir_crear_procesos() -> Resultado<()> {
    let sin_clone_thread = SeccompCondition::new(
        0,
        SeccompCmpArgLen::Qword,
        SeccompCmpOp::MaskedEq(libc::CLONE_THREAD as u64),
        0,
    )
    .and_then(|condicion| SeccompRule::new(vec![condicion]))
    .map_err(|e| ErrorApp::Sandbox(format!("regla seccomp de clone inválida: {e}")))?;
    let mut reglas = BTreeMap::from([
        (libc::SYS_clone, vec![sin_clone_thread]),
        (libc::SYS_clone3, Vec::new()),
    ]);
    #[cfg(target_arch = "x86_64")]
    reglas.extend([(libc::SYS_fork, Vec::new()), (libc::SYS_vfork, Vec::new())]);
    instalar_filtro(reglas, SeccompAction::Errno(ERRNO_CREAR_PROCESO))
}

/// Hace fallar toda apertura de archivos con [`ERRNO_ABRIR_ARCHIVO`].
fn impedir_abrir_archivos() -> Resultado<()> {
    let mut reglas = BTreeMap::from([
        (libc::SYS_openat, Vec::new()),
        (libc::SYS_openat2, Vec::new()),
    ]);
    #[cfg(target_arch = "x86_64")]
    reglas.insert(libc::SYS_open, Vec::new());
    instalar_filtro(reglas, SeccompAction::Errno(ERRNO_ABRIR_ARCHIVO))
}

/// Mata el proceso ante cualquier llamada fuera de [`LLAMADAS_PERMITIDAS`], o
/// dentro de ella con argumentos no permitidos. Solo hay lista medida para
/// x86_64: en otra arquitectura falla cerrado, nunca deja el Worker sin filtro.
fn aplicar_lista_blanca() -> Resultado<()> {
    if !cfg!(target_arch = "x86_64") {
        return Err(ErrorApp::Sandbox(format!(
            "no hay lista blanca seccomp medida para la arquitectura {}",
            std::env::consts::ARCH
        )));
    }
    let mut reglas: BTreeMap<i64, Vec<SeccompRule>> = LLAMADAS_PERMITIDAS
        .iter()
        .map(|&llamada| (llamada, Vec::new()))
        .collect();
    for (llamada, condiciones) in condiciones_de_argumentos()? {
        // Solo restringe llamadas de la lista: una condición nunca añade una.
        if let Some(entrada) = reglas.get_mut(&llamada) {
            *entrada = condiciones;
        }
    }
    instalar_filtro_con(reglas, SeccompAction::KillProcess, SeccompAction::Allow)
}

/// Argumentos permitidos de las llamadas de la lista que los admiten: cada una
/// se permite si cumple **alguna** de sus reglas. Los valores son los medidos en
/// el inventario; uno nuevo y legítimo aparecería como muerte del Worker en la
/// suite de Linux.
///
/// # Errors
/// [`ErrorApp::Sandbox`] si alguna regla es inválida.
fn condiciones_de_argumentos() -> Resultado<Vec<(i64, Vec<SeccompRule>)>> {
    let sin_exec = || regla(2, SeccompCmpOp::MaskedEq(libc::PROT_EXEC as u64), 0);
    Ok(vec![
        // W^X: nada de memoria ejecutable.
        (libc::SYS_mmap, vec![sin_exec()?]),
        (libc::SYS_mprotect, vec![sin_exec()?]),
        // Solo poner nombre a un hilo (Tokio y std).
        (
            libc::SYS_prctl,
            vec![regla(0, SeccompCmpOp::Eq, libc::PR_SET_NAME as u64)?],
        ),
        (
            libc::SYS_madvise,
            vec![
                regla(2, SeccompCmpOp::Eq, MADV_GUARD_INSTALL)?,
                regla(2, SeccompCmpOp::Eq, libc::MADV_DONTNEED as u64)?,
            ],
        ),
        // Duplicar un descriptor con cierre en `exec` (Tokio, al crear el runtime)
        // y leer los indicadores de un descriptor propio (medido tras `socketpair`
        // en compilación de depuración; no cambia nada).
        (
            libc::SYS_fcntl,
            vec![
                regla(1, SeccompCmpOp::Eq, libc::F_DUPFD_CLOEXEC as u64)?,
                regla(1, SeccompCmpOp::Eq, libc::F_GETFD as u64)?,
            ],
        ),
    ])
}

/// Regla de una sola condición sobre los 32 bits bajos del argumento
/// `argumento` (todos los valores filtrados son enteros de 32 bits).
fn regla(argumento: u8, operador: SeccompCmpOp, valor: u64) -> Resultado<SeccompRule> {
    SeccompCondition::new(argumento, SeccompCmpArgLen::Dword, operador, valor)
        .and_then(|condicion| SeccompRule::new(vec![condicion]))
        .map_err(|e| ErrorApp::Sandbox(format!("regla seccomp inválida: {e}")))
}

/// Instala en todos los hilos un filtro que aplica `accion` a las llamadas de
/// `reglas` y permite el resto. Los filtros se apilan: el núcleo aplica la
/// acción más restrictiva de todos ellos.
fn instalar_filtro(
    reglas: BTreeMap<i64, Vec<SeccompRule>>,
    accion: SeccompAction,
) -> Resultado<()> {
    instalar_filtro_con(reglas, SeccompAction::Allow, accion)
}

/// Instala en todos los hilos un filtro que aplica `si_coincide` a las llamadas
/// de `reglas` y `si_no` al resto.
fn instalar_filtro_con(
    reglas: BTreeMap<i64, Vec<SeccompRule>>,
    si_no: SeccompAction,
    si_coincide: SeccompAction,
) -> Resultado<()> {
    let arquitectura = TargetArch::try_from(std::env::consts::ARCH)
        .map_err(|e| ErrorApp::Sandbox(format!("arquitectura no soportada por seccomp: {e}")))?;
    let filtro = SeccompFilter::new(reglas, si_no, si_coincide, arquitectura)
        .map_err(|e| ErrorApp::Sandbox(format!("filtro seccomp inválido: {e}")))?;
    let programa = BpfProgram::try_from(filtro)
        .map_err(|e| ErrorApp::Sandbox(format!("compilación BPF fallida: {e}")))?;
    apply_filter_all_threads(&programa)
        .map_err(|e| ErrorApp::Sandbox(format!("no se pudo instalar seccomp: {e}")))
}
