//! Barreras de la lista blanca seccomp del Worker de Linux.
//!
//! Cada escenario se ejecuta en un hijo de este mismo binario (relanzado con `--exact`), que se
//! confina como el Worker real y hace una sola cosa; el padre comprueba cómo terminó. Así una
//! muerte por SIGSYS no se lleva por delante al ejecutor de pruebas. El escenario «vida normal»
//! es además el arnés que se pasa bajo `strace -ff` para medir llamadas que el arnés del
//! repertorio no recorre (fin ordenado de un hilo, esperas, reloj, cierre, vuelta de una señal).
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader};
use std::os::fd::AsRawFd;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};
use wodw::worker::sandbox::linux::LLAMADAS_PERMITIDAS;

/// Variable de entorno con la que el padre pide al hijo un escenario.
const VARIABLE_ESCENARIO: &str = "WODW_ESCENARIO_SECCOMP";
/// Nombre de la prueba que hace de hijo (se relanza con `--exact`).
const PRUEBA_HIJO: &str = "escenario_hijo";
/// Marca con la que el hijo avisa de que ya está confinado y espera la señal. Va al final de una
/// línea: con `--nocapture`, libtest escribe antes «test escenario_hijo ... » sin salto de línea.
const MARCA_LISTO: &str = "WODW-HIJO-LISTO";
/// Espera corta del hijo: basta para entrar en `clock_nanosleep`.
const ESPERA_CORTA: Duration = Duration::from_millis(10);
/// Tope de espera de la señal del padre antes de darla por perdida.
const TOPE_SENAL: Duration = Duration::from_secs(10);
/// Código de salida del hijo cuando el escenario se completa vivo.
const SALIDA_CORRECTA: i32 = 0;
/// Código de salida del hijo cuando la señal del padre no llegó a tiempo.
const SALIDA_SIN_SENAL: i32 = 3;
/// Código de salida del hijo cuando una llamada que debía fallar con un error no lo hizo.
const SALIDA_ERRNO_INESPERADO: i32 = 4;
/// Tamaño de las páginas que piden los escenarios (página mínima de x86_64).
const TAMANO_PAGINA: usize = 4096;
/// Ruta que no existe: Landlock no llega a evaluarla, solo seccomp puede dar EACCES.
const RUTA_INEXISTENTE: &str = "/wodw-no-existe-ca30-10";

/// Llamadas que nunca pueden entrar en la lista (las peligrosas, más `pkey_mprotect`, que esquivaría
/// el W^X de `mprotect`). Vive aquí, separada del código que vigila.
const NUNCA_PERMITIDAS: &[(libc::c_long, &str)] = &[
    (libc::SYS_io_uring_setup, "io_uring_setup"),
    (libc::SYS_io_uring_enter, "io_uring_enter"),
    (libc::SYS_io_uring_register, "io_uring_register"),
    (libc::SYS_bpf, "bpf"),
    (libc::SYS_userfaultfd, "userfaultfd"),
    (libc::SYS_perf_event_open, "perf_event_open"),
    (libc::SYS_keyctl, "keyctl"),
    (libc::SYS_add_key, "add_key"),
    (libc::SYS_request_key, "request_key"),
    (libc::SYS_mount, "mount"),
    (libc::SYS_umount2, "umount2"),
    (libc::SYS_unshare, "unshare"),
    (libc::SYS_setns, "setns"),
    (libc::SYS_pivot_root, "pivot_root"),
    (libc::SYS_kexec_load, "kexec_load"),
    (libc::SYS_init_module, "init_module"),
    (libc::SYS_finit_module, "finit_module"),
    (libc::SYS_ptrace, "ptrace"),
    (libc::SYS_execve, "execve"),
    (libc::SYS_execveat, "execveat"),
    (libc::SYS_pkey_mprotect, "pkey_mprotect"),
];

static SENAL_RECIBIDA: AtomicBool = AtomicBool::new(false);

extern "C" fn manejador(_senal: libc::c_int) {
    SENAL_RECIBIDA.store(true, Ordering::SeqCst);
}

// ---------------------------------------------------------------------------------------------
// Lado del hijo
// ---------------------------------------------------------------------------------------------

/// Hace de hijo solo cuando el padre se lo pide; en una ejecución normal no hace nada.
#[test]
fn escenario_hijo() {
    let Ok(escenario) = std::env::var(VARIABLE_ESCENARIO) else {
        return;
    };
    match escenario.as_str() {
        "vida_normal" => vida_normal(),
        "personality" => personality(),
        "hilo_previo" => hilo_previo(),
        "apertura" => apertura(),
        "memoria_ejecutable" => memoria_ejecutable(),
        "mapeo_ejecutable" => mapeo_ejecutable(),
        "prctl_ajeno" => prctl_ajeno(),
        "madvise_ajeno" => madvise_ajeno(),
        "fcntl_ajeno" => fcntl_ajeno(),
        "apertura_inexistente" => apertura_inexistente(),
        otro => panic!("escenario desconocido: {otro}"),
    }
}

fn confinar() {
    wodw::worker::sandbox::aplicar_sandbox_proceso_actual(u64::MAX)
        .expect("el confinamiento debe aplicarse");
}

/// (k) Hilo que termina, espera, reloj, cierre de un descriptor y vuelta de un manejador de la
/// señal que envía el padre. Sale con [`SALIDA_CORRECTA`].
fn vida_normal() {
    instalar_manejador();
    confinar();
    let hilo = std::thread::spawn(|| 7);
    assert_eq!(hilo.join().expect("el hilo debe terminar"), 7);
    std::thread::sleep(ESPERA_CORTA);
    let _ = (Instant::now(), SystemTime::now());
    let (a, b) = std::os::unix::net::UnixStream::pair().expect("socketpair local");
    drop((a, b));

    println!("{MARCA_LISTO}");
    let inicio = Instant::now();
    while !SENAL_RECIBIDA.load(Ordering::SeqCst) {
        if inicio.elapsed() > TOPE_SENAL {
            std::process::exit(SALIDA_SIN_SENAL);
        }
        std::thread::sleep(ESPERA_CORTA);
    }
    std::process::exit(SALIDA_CORRECTA);
}

/// (d) Una llamada inocua que no está en la lista: el filtro debe matar el proceso.
fn personality() {
    confinar();
    // `0xffffffff` solo consulta la personalidad actual, sin cambiarla.
    // SAFETY: llamada sin punteros; consultar la personalidad no tiene efectos.
    let _ = unsafe { libc::personality(0xffff_ffff) };
    std::process::exit(SALIDA_CORRECTA);
}

/// (h) Un hilo creado ANTES de confinar también queda filtrado (TSYNC): su `socket` lo mata.
fn hilo_previo() {
    let (avisar, esperar) = std::sync::mpsc::channel::<()>();
    let hilo = std::thread::spawn(move || {
        esperar.recv().expect("aviso del hilo principal");
        // SAFETY: llamada sin punteros; si el filtro alcanza a este hilo, no vuelve.
        let _ = unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) };
    });
    confinar();
    avisar.send(()).expect("avisar al hilo previo");
    let _ = hilo.join();
    std::process::exit(SALIDA_CORRECTA);
}

/// (j) La apilación: `openat` lo resuelve el filtro de errores (EACCES) y no la muerte.
fn apertura() {
    confinar();
    match std::fs::File::open("/etc/hostname") {
        Err(e) if e.raw_os_error() == Some(libc::EACCES) => std::process::exit(SALIDA_CORRECTA),
        _ => std::process::exit(SALIDA_ERRNO_INESPERADO),
    }
}

/// (m) W^X: pedir memoria ejecutable con `mprotect` mata el proceso.
fn memoria_ejecutable() {
    confinar();
    // SAFETY: página anónima propia; se cambia su protección y no se ejecuta nada en ella.
    unsafe {
        let pagina = libc::mmap(
            std::ptr::null_mut(),
            TAMANO_PAGINA,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        );
        assert_ne!(pagina, libc::MAP_FAILED, "mmap de una página");
        let _ = libc::mprotect(pagina, TAMANO_PAGINA, libc::PROT_READ | libc::PROT_EXEC);
    }
    std::process::exit(SALIDA_CORRECTA);
}

/// (m2) W^X también en `mmap`: pedir de entrada una página ejecutable mata el proceso.
fn mapeo_ejecutable() {
    confinar();
    // SAFETY: mapeo anónimo propio; si el filtro falla, la página no se usa.
    let _ = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            TAMANO_PAGINA,
            libc::PROT_READ | libc::PROT_EXEC,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    std::process::exit(SALIDA_CORRECTA);
}

/// (l1) `prctl` solo admite `PR_SET_NAME`: una consulta inocua de otra opción mata el proceso.
fn prctl_ajeno() {
    confinar();
    // SAFETY: llamada sin punteros; `PR_GET_DUMPABLE` solo consulta.
    let _ = unsafe { libc::prctl(libc::PR_GET_DUMPABLE) };
    std::process::exit(SALIDA_CORRECTA);
}

/// (l2) `madvise` solo admite `MADV_GUARD_INSTALL` y `MADV_DONTNEED`: `MADV_DONTFORK` mata.
fn madvise_ajeno() {
    let pagina = pagina_propia();
    confinar();
    // SAFETY: página anónima propia, del tamaño exacto con que se mapeó.
    let _ = unsafe { libc::madvise(pagina, TAMANO_PAGINA, libc::MADV_DONTFORK) };
    std::process::exit(SALIDA_CORRECTA);
}

/// (l3) `fcntl` solo admite `F_DUPFD_CLOEXEC` y `F_GETFD`: una consulta `F_GETFL` mata.
fn fcntl_ajeno() {
    let (extremo, _otro) = std::os::unix::net::UnixStream::pair().expect("socketpair local");
    confinar();
    // SAFETY: descriptor propio y abierto; `F_GETFL` solo consulta.
    let _ = unsafe { libc::fcntl(extremo.as_raw_fd(), libc::F_GETFL) };
    std::process::exit(SALIDA_CORRECTA);
}

/// (i2) El EACCES de la apertura viene de seccomp y no solo de Landlock: con una ruta que no
/// existe, Landlock no llega a decidir y sin el filtro de apertura el error sería ENOENT.
fn apertura_inexistente() {
    confinar();
    match std::fs::File::open(RUTA_INEXISTENTE) {
        Err(e) if e.raw_os_error() == Some(libc::EACCES) => std::process::exit(SALIDA_CORRECTA),
        _ => std::process::exit(SALIDA_ERRNO_INESPERADO),
    }
}

/// Una página anónima de lectura y escritura, pedida antes de confinar.
fn pagina_propia() -> *mut libc::c_void {
    // SAFETY: mapeo anónimo sin archivo; se comprueba el fallo antes de devolverlo.
    let pagina = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            TAMANO_PAGINA,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    assert_ne!(pagina, libc::MAP_FAILED, "mmap de una página");
    pagina
}

fn instalar_manejador() {
    // SAFETY: estructura inicializada a cero y manejador `extern "C"` que solo escribe un
    // atómico (seguro en contexto de señal).
    let resultado = unsafe {
        let mut accion: libc::sigaction = std::mem::zeroed();
        accion.sa_sigaction = manejador as extern "C" fn(libc::c_int) as usize;
        libc::sigemptyset(&mut accion.sa_mask);
        libc::sigaction(libc::SIGUSR1, &accion, std::ptr::null_mut())
    };
    assert_eq!(resultado, 0, "no se pudo instalar el manejador de SIGUSR1");
}

// ---------------------------------------------------------------------------------------------
// Lado del padre
// ---------------------------------------------------------------------------------------------

/// Lanza el escenario en un hijo; si el hijo avisa con [`MARCA_LISTO`], le envía SIGUSR1.
fn ejecutar_escenario(escenario: &str) -> ExitStatus {
    let mut hijo = Command::new(std::env::current_exe().expect("ruta del binario de pruebas"))
        .args(["--exact", PRUEBA_HIJO, "--nocapture", "--test-threads=1"])
        .env(VARIABLE_ESCENARIO, escenario)
        .stdout(Stdio::piped())
        .spawn()
        .expect("lanzar el hijo");
    let salida = hijo.stdout.take().expect("salida del hijo");
    let listo = BufReader::new(salida)
        .lines()
        .map_while(Result::ok)
        .any(|linea| linea.ends_with(MARCA_LISTO));
    if listo {
        let pid = libc::pid_t::try_from(hijo.id()).expect("pid del hijo");
        // SAFETY: `kill` sobre el pid de un hijo propio que aún no se ha esperado.
        assert_eq!(unsafe { libc::kill(pid, libc::SIGUSR1) }, 0);
    }
    hijo.wait().expect("esperar al hijo")
}

fn exigir_vivo(estado: ExitStatus) {
    assert_eq!(
        estado.signal(),
        None,
        "el hijo murió por la señal {:?} (SIGSYS = {}): falta una llamada en la lista",
        estado.signal(),
        libc::SIGSYS
    );
    assert_eq!(
        estado.code(),
        Some(SALIDA_CORRECTA),
        "estado del hijo: {estado}"
    );
}

fn exigir_sigsys(estado: ExitStatus) {
    assert_eq!(
        estado.signal(),
        Some(libc::SIGSYS),
        "el hijo debía morir por SIGSYS y terminó así: {estado}"
    );
}

/// (k) Confinado, el hijo completa la vida normal de un proceso y sale con 0.
#[test]
fn el_worker_confinado_completa_la_vida_normal_de_un_proceso() {
    exigir_vivo(ejecutar_escenario("vida_normal"));
}

/// (d) Fuera de la lista, muerte: `personality` mata al hijo con SIGSYS.
#[test]
fn una_llamada_fuera_de_la_lista_mata_al_worker() {
    exigir_sigsys(ejecutar_escenario("personality"));
}

/// (h) El filtro alcanza a los hilos que ya existían al confinar.
#[test]
fn el_filtro_alcanza_a_los_hilos_previos() {
    exigir_sigsys(ejecutar_escenario("hilo_previo"));
}

/// (j) `openat` devuelve EACCES y el hijo sigue vivo: la lista blanca no le gana al filtro de
/// errores.
#[test]
fn abrir_un_archivo_falla_con_eacces_sin_matar() {
    exigir_vivo(ejecutar_escenario("apertura"));
}

/// (m) Memoria ejecutable prohibida: `mprotect` con `PROT_EXEC` mata al hijo.
#[test]
fn pedir_memoria_ejecutable_mata_al_worker() {
    exigir_sigsys(ejecutar_escenario("memoria_ejecutable"));
}

/// (m2) Memoria ejecutable prohibida también en `mmap`.
#[test]
fn mapear_memoria_ejecutable_mata_al_worker() {
    exigir_sigsys(ejecutar_escenario("mapeo_ejecutable"));
}

/// (l1) `prctl` con una opción distinta de `PR_SET_NAME` mata al hijo.
#[test]
fn prctl_fuera_de_su_condicion_mata_al_worker() {
    exigir_sigsys(ejecutar_escenario("prctl_ajeno"));
}

/// (l2) `madvise` con un consejo no permitido mata al hijo.
#[test]
fn madvise_fuera_de_su_condicion_mata_al_worker() {
    exigir_sigsys(ejecutar_escenario("madvise_ajeno"));
}

/// (l3) `fcntl` con una orden no permitida mata al hijo.
#[test]
fn fcntl_fuera_de_su_condicion_mata_al_worker() {
    exigir_sigsys(ejecutar_escenario("fcntl_ajeno"));
}

/// (i2) Abrir una ruta inexistente da EACCES (seccomp) y no ENOENT (lo que dejaría Landlock).
#[test]
fn la_apertura_falla_por_seccomp_aunque_landlock_no_decida() {
    exigir_vivo(ejecutar_escenario("apertura_inexistente"));
}

/// (e) Ninguna llamada peligrosa está en la lista blanca.
#[test]
fn la_lista_no_contiene_llamadas_peligrosas() {
    let presentes: Vec<&str> = NUNCA_PERMITIDAS
        .iter()
        .filter(|(numero, _)| LLAMADAS_PERMITIDAS.contains(numero))
        .map(|&(_, nombre)| nombre)
        .collect();
    assert!(
        presentes.is_empty(),
        "llamadas prohibidas en la lista: {presentes:?}"
    );
}
