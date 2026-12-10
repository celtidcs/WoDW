//! Barreras de seguridad: portapapeles efímero auto-vaciable (M4).
//!
//! Mitiga la fuga de URLs onion, contraseñas o datos confidenciales copiados
//! desde WoDW, purgándolos del portapapeles del sistema tras un plazo
//! configurable (15 segundos por defecto).
//!
//! Invariante de no-interferencia: al cumplirse el plazo, únicamente se borra
//! el portapapeles si el contenido sigue siendo el que copió WoDW (comprobado
//! por huella criptográfica SHA3-256). Si el usuario o una aplicación externa
//! colocó otro contenido en el portapapeles entre medias, no se toca.
//!
//! Al activarse el botón del pánico o cerrar la aplicación, la purga se
//! ejecuta de forma inmediata si el contenido coincide.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wodw::configuracion::{ConfiguracionSeguridad, ConfiguracionWodw};
use wodw::seguridad::portapapeles::{AccesoPortapapeles, ControlPortapapelesEfimero};

/// Implementación simulada en memoria del portapapeles del sistema para pruebas deterministas.
#[derive(Default, Clone)]
struct PortapapelesSimulado {
    contenido: Arc<std::sync::Mutex<Option<String>>>,
    vaciado_llamado: Arc<AtomicBool>,
}

impl PortapapelesSimulado {
    fn nuevo(inicial: Option<&str>) -> Self {
        Self {
            contenido: Arc::new(std::sync::Mutex::new(inicial.map(String::from))),
            vaciado_llamado: Arc::new(AtomicBool::new(false)),
        }
    }

    fn poner(&self, texto: &str) {
        *self.contenido.lock().unwrap() = Some(texto.to_string());
    }

    fn contenido_actual(&self) -> Option<String> {
        self.contenido.lock().unwrap().clone()
    }
}

impl AccesoPortapapeles for PortapapelesSimulado {
    fn leer_texto(&self) -> Option<String> {
        self.contenido.lock().unwrap().clone()
    }

    fn vaciar(&self) -> bool {
        self.vaciado_llamado.store(true, Ordering::SeqCst);
        *self.contenido.lock().unwrap() = None;
        true
    }
}

fn raw_input_enfocado() -> egui::RawInput {
    egui::RawInput {
        focused: true,
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1024.0, 768.0),
        )),
        ..Default::default()
    }
}

#[test]
fn imitacion_ctrl_c_en_fotograma() {
    let cfg = ConfiguracionWodw::default();
    let portapapeles_simulado = PortapapelesSimulado::nuevo(None);
    let mut v = wodw::ui::VentanaPrincipal::nueva_con_portapapeles(
        cfg,
        None,
        Box::new(|| {}),
        Box::new(portapapeles_simulado.clone()),
    );
    let ctx = egui::Context::default();

    // Fotograma 1: Dibuja la interfaz inicializando widgets
    let raw1 = raw_input_enfocado();
    let s1 = ctx.run_ui(raw1, |ui| v.dibujar(ui));
    s1.drop_without_applying_deltas();

    // Solicitamos el foco para la barra de navegación
    let id_barra = egui::Id::unique("barra_direcciones");
    ctx.memory_mut(|m| m.request_focus(id_barra));

    // Fotograma 2: Introducimos texto y seleccionamos todo con Ctrl+A
    let mut raw2 = raw_input_enfocado();
    raw2.events
        .push(egui::Event::Text("http://secreto12345.onion".to_string()));
    raw2.events.push(egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    let s2 = ctx.run_ui(raw2, |ui| v.dibujar(ui));
    s2.drop_without_applying_deltas();

    // Fotograma 3: Enviamos el evento de copia (Ctrl+C)
    let mut raw3 = raw_input_enfocado();
    raw3.events.push(egui::Event::Copy);
    let s3 = ctx.run_ui(raw3, |ui| v.dibujar(ui));
    s3.drop_without_applying_deltas();

    assert!(
        v.portapapeles().esta_pendiente(),
        "El Ctrl+C real sobre la barra de navegación debe registrar la copia efímera al final del fotograma"
    );
}

#[test]
fn opcion_purga_portapapeles_esta_activa_por_defecto() {
    let seg = ConfiguracionSeguridad::default();
    assert_eq!(
        seg.segundos_portapapeles, 15,
        "La purga del portapapeles debe estar activa con 15 segundos por defecto"
    );
}

#[test]
fn opcion_se_lee_de_wodw_toml() {
    let toml_inactivo = r#"
[seguridad]
segundos_portapapeles = 0
"#;
    let cfg: ConfiguracionWodw = toml::from_str(toml_inactivo).expect("deserializar toml");
    assert_eq!(cfg.seguridad.segundos_portapapeles, 0);

    let toml_personalizado = r#"
[seguridad]
segundos_portapapeles = 45
"#;
    let cfg_activa: ConfiguracionWodw =
        toml::from_str(toml_personalizado).expect("deserializar toml");
    assert_eq!(cfg_activa.seguridad.segundos_portapapeles, 45);
}

#[test]
fn purga_borra_el_portapapeles_si_el_contenido_no_ha_cambiado() {
    let mut control = ControlPortapapelesEfimero::nuevo(15);
    let portapapeles = PortapapelesSimulado::nuevo(None);
    let t0 = Instant::now();

    let texto_sensible = "http://ejemplo54321onionaddress.onion/secreto";
    portapapeles.poner(texto_sensible);
    control.registrar_copia(texto_sensible, t0);

    // A los 7 segundos: no debe purgarse todavía
    let t7 = t0 + Duration::from_secs(7);
    let purgado = control.revisar_y_purgar(t7, &portapapeles);
    assert!(!purgado, "A los 7s no debe purgar si el límite es 15s");
    assert_eq!(
        portapapeles.contenido_actual().as_deref(),
        Some(texto_sensible),
        "El contenido debe permanecer intacto a los 7s"
    );

    // A los 15 segundos: debe purgarse
    let t15 = t0 + Duration::from_secs(15);
    let purgado = control.revisar_y_purgar(t15, &portapapeles);
    assert!(purgado, "A los 15s debe ejecutarse la purga");
    assert!(
        portapapeles.contenido_actual().is_none(),
        "El portapapeles debe estar vacío tras la purga"
    );
    assert!(portapapeles.vaciado_llamado.load(Ordering::SeqCst));
}

#[test]
fn purga_no_toca_el_portapapeles_si_el_usuario_copio_otra_cosa() {
    let mut control = ControlPortapapelesEfimero::nuevo(30);
    let portapapeles = PortapapelesSimulado::nuevo(None);
    let t0 = Instant::now();

    let texto_wodw = "http://direccion_confidencial_wodw.onion";
    portapapeles.poner(texto_wodw);
    control.registrar_copia(texto_wodw, t0);

    // El usuario copia otra cosa desde otra aplicación a los 10 segundos
    let texto_externo = "Nota personal del usuario que no debe borrarse";
    portapapeles.poner(texto_externo);

    // A los 35 segundos expira el temporizador de WoDW
    let t35 = t0 + Duration::from_secs(35);
    let purgado = control.revisar_y_purgar(t35, &portapapeles);
    assert!(
        !purgado,
        "No debe vaciar el portapapeles si el contenido ha cambiado externamente"
    );
    assert_eq!(
        portapapeles.contenido_actual().as_deref(),
        Some(texto_externo),
        "El contenido ajeno debe permanecer intacto en el portapapeles"
    );
}

#[test]
fn purga_inmediata_limpia_sin_esperar_el_plazo() {
    let mut control = ControlPortapapelesEfimero::nuevo(30);
    let portapapeles = PortapapelesSimulado::nuevo(None);
    let t0 = Instant::now();

    let texto = "token_de_acceso_super_secreto";
    portapapeles.poner(texto);
    control.registrar_copia(texto, t0);

    // Activación de pánico o cierre al segundo 2
    let purgado = control.purga_inmediata(&portapapeles);
    assert!(purgado, "La purga inmediata debe surtir efecto");
    assert!(
        portapapeles.contenido_actual().is_none(),
        "El portapapeles debe quedar vacío inmediatamente"
    );
}

#[test]
fn purga_desactivada_con_cero_no_hace_nada() {
    let mut control = ControlPortapapelesEfimero::nuevo(0);
    let portapapeles = PortapapelesSimulado::nuevo(None);
    let t0 = Instant::now();

    let texto = "texto_sin_purga";
    portapapeles.poner(texto);
    control.registrar_copia(texto, t0);

    let t100 = t0 + Duration::from_secs(100);
    let purgado = control.revisar_y_purgar(t100, &portapapeles);
    assert!(!purgado, "Con 0 segundos no debe purgarse nunca");
    assert_eq!(portapapeles.contenido_actual().as_deref(), Some(texto));
}

#[test]
fn ventana_principal_registra_copia_en_fotograma_y_purga_en_panico() {
    let cfg = ConfiguracionWodw::default();
    let simulado = PortapapelesSimulado::nuevo(Some("dato_privado_de_sesion"));
    let mut v = wodw::ui::VentanaPrincipal::nueva_con_portapapeles(
        cfg,
        None,
        Box::new(|| {}),
        Box::new(simulado.clone()),
    );
    let ctx = egui::Context::default();
    assert!(!v.portapapeles().esta_pendiente());

    // Simulamos un fotograma donde un widget dentro de la interfaz copia texto
    let salida = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.ctx().copy_text("dato_privado_de_sesion".to_string());
        v.dibujar(ui);
    });
    salida.drop_without_applying_deltas();

    assert!(
        v.portapapeles().esta_pendiente(),
        "El texto copiado durante el fotograma debe registrarse en el controlador efímero"
    );

    v.activar_panico();
    assert!(
        !v.portapapeles().esta_pendiente(),
        "El botón del pánico debe purgar inmediatamente la copia pendiente"
    );
    assert!(
        simulado.vaciado_llamado.load(Ordering::SeqCst),
        "El botón del pánico debe solicitar el vaciado al portapapeles"
    );
    assert!(
        simulado.contenido_actual().is_none(),
        "El portapapeles simulado debe quedar vacío tras el pánico"
    );
}

/// Acceso sin portapapeles real (como en Linux): cuenta las lecturas que se le piden.
#[derive(Default)]
struct PortapapelesNoDisponible {
    lecturas: std::sync::atomic::AtomicUsize,
}

impl AccesoPortapapeles for PortapapelesNoDisponible {
    fn leer_texto(&self) -> Option<String> {
        self.lecturas.fetch_add(1, Ordering::SeqCst);
        None
    }

    fn vaciar(&self) -> bool {
        false
    }

    fn disponible(&self) -> bool {
        false
    }
}

#[test]
fn sin_portapapeles_disponible_la_copia_no_queda_pendiente_para_siempre() {
    let acceso = PortapapelesNoDisponible::default();
    let inicio = Instant::now();
    let mut control = ControlPortapapelesEfimero::nuevo(15);
    control.registrar_copia("http://ejemplo.onion", inicio);

    let tras_plazo = inicio + Duration::from_secs(16);
    for _ in 0..1000 {
        assert!(!control.revisar_y_purgar(tras_plazo, &acceso));
    }

    assert!(
        !control.esta_pendiente(),
        "sin acceso real la copia no puede seguir pendiente"
    );
    assert_eq!(
        acceso.lecturas.load(Ordering::SeqCst),
        0,
        "no debe intentar leer un portapapeles que no está disponible"
    );
}

/// Acceso cuyo portapapeles se abre pero no contiene texto (vacío o con otro formato).
#[derive(Default)]
struct PortapapelesSinTexto {
    vaciados: std::sync::atomic::AtomicUsize,
}

impl AccesoPortapapeles for PortapapelesSinTexto {
    fn leer_texto(&self) -> Option<String> {
        Some(String::new())
    }

    fn vaciar(&self) -> bool {
        self.vaciados.fetch_add(1, Ordering::SeqCst);
        true
    }
}

/// Acceso disponible pero ocupado por otro programa en este instante.
struct PortapapelesOcupado;

impl AccesoPortapapeles for PortapapelesOcupado {
    fn leer_texto(&self) -> Option<String> {
        None
    }

    fn vaciar(&self) -> bool {
        false
    }
}

#[test]
fn sin_texto_en_el_portapapeles_la_copia_se_olvida_sin_vaciar_nada() {
    let acceso = PortapapelesSinTexto::default();
    let inicio = Instant::now();
    let mut control = ControlPortapapelesEfimero::nuevo(15);
    control.registrar_copia("http://ejemplo.onion", inicio);

    assert!(!control.revisar_y_purgar(inicio + Duration::from_secs(16), &acceso));
    assert!(
        !control.esta_pendiente(),
        "sin texto, la copia de WoDW ya no está: no puede quedar pendiente"
    );
    assert_eq!(
        acceso.vaciados.load(Ordering::SeqCst),
        0,
        "no se vacía lo que no es de WoDW"
    );
}

#[test]
fn con_el_portapapeles_ocupado_la_copia_sigue_pendiente_para_reintentar() {
    let inicio = Instant::now();
    let mut control = ControlPortapapelesEfimero::nuevo(15);
    control.registrar_copia("http://ejemplo.onion", inicio);

    assert!(!control.revisar_y_purgar(inicio + Duration::from_secs(16), &PortapapelesOcupado));
    assert!(control.esta_pendiente());
}

/// En Windows el acceso real está siempre disponible.
#[cfg(windows)]
#[test]
fn en_windows_el_acceso_real_esta_disponible() {
    use wodw::seguridad::portapapeles::PortapapelesSistema;
    assert!(PortapapelesSistema.disponible());
}

/// En Linux, sin servidor gráfico el acceso real no está disponible y las copias no quedan
/// pendientes. Se comprueba en un proceso hijo sin `DISPLAY` ni `WAYLAND_DISPLAY`, para no
/// tocar el entorno de las demás pruebas.
#[cfg(target_os = "linux")]
#[test]
fn en_linux_sin_pantalla_el_acceso_real_no_esta_disponible() {
    let salida = std::process::Command::new(std::env::current_exe().expect("ejecutable"))
        .args([
            "--exact",
            "hijo_disponibilidad_sin_pantalla",
            "--ignored",
            "--nocapture",
        ])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("lanzar el hijo");
    let texto = String::from_utf8_lossy(&salida.stdout);
    assert!(salida.status.success(), "el hijo falló: {texto}");
    assert!(
        texto.contains("disponible=false"),
        "salida del hijo: {texto}"
    );
}

/// Proceso hijo de `en_linux_sin_pantalla_el_acceso_real_no_esta_disponible`.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "proceso hijo: lo lanza en_linux_sin_pantalla_el_acceso_real_no_esta_disponible"]
fn hijo_disponibilidad_sin_pantalla() {
    use wodw::seguridad::portapapeles::PortapapelesSistema;
    println!("disponible={}", PortapapelesSistema.disponible());
}

/// Copia al portapapeles real como la interfaz. En Linux mantiene vivo su manejador de `arboard`
/// toda la prueba, igual que `egui-winit` durante la sesión: al soltar el último manejador, X11
/// pierde la selección y el texto copiado desaparece.
#[cfg(target_os = "linux")]
struct Copiador(arboard::Clipboard);

#[cfg(target_os = "linux")]
impl Copiador {
    fn nuevo() -> Self {
        Self(arboard::Clipboard::new().expect("portapapeles X11"))
    }

    fn copiar(&mut self, texto: &str) {
        self.0.set_text(texto).expect("copiar al portapapeles X11");
    }
}

/// Copia al portapapeles real como otro programa (en Windows el texto queda en el sistema).
#[cfg(windows)]
struct Copiador;

#[cfg(windows)]
impl Copiador {
    fn nuevo() -> Self {
        Self
    }

    fn copiar(&mut self, texto: &str) {
        clipboard_win::set_clipboard_string(texto).expect("copiar al portapapeles de Windows");
    }
}

/// Portapapeles real del sistema. Necesita escritorio: en Linux, con X11 (aquí `:99`),
/// `DISPLAY=:99 cargo test --test barreras_portapapeles -- --ignored`; en Windows, en la
/// sesión interactiva.
#[cfg(any(target_os = "linux", windows))]
#[test]
#[ignore = "necesita escritorio (Linux: DISPLAY=:99; Windows: sesión interactiva) y --ignored"]
fn portapapeles_real_purga_solo_la_copia_de_wodw() {
    use wodw::seguridad::portapapeles::PortapapelesSistema;
    let sistema = PortapapelesSistema;
    assert!(
        sistema.disponible(),
        "portapapeles no disponible (DISPLAY={:?})",
        std::env::var("DISPLAY")
    );
    let mut interfaz = Copiador::nuevo();
    let inicio = Instant::now();
    let tras_plazo = inicio + Duration::from_secs(16);

    // 1. La copia de WoDW se purga al cumplirse el plazo.
    interfaz.copiar("copia de WoDW");
    let mut control = ControlPortapapelesEfimero::nuevo(15);
    control.registrar_copia("copia de WoDW", inicio);
    assert!(
        control.revisar_y_purgar(tras_plazo, &sistema),
        "debía purgarse"
    );
    assert_eq!(
        sistema.leer_texto().as_deref(),
        Some(""),
        "el texto sigue ahí"
    );

    // 2. Lo que se copia después no se toca.
    interfaz.copiar("copia de WoDW 2");
    control.registrar_copia("copia de WoDW 2", inicio);
    interfaz.copiar("texto ajeno");
    assert!(!control.revisar_y_purgar(tras_plazo, &sistema));
    assert_eq!(sistema.leer_texto().as_deref(), Some("texto ajeno"));
    assert!(!control.esta_pendiente());

    // 3. Vaciado por otro programa: la copia se olvida.
    interfaz.copiar("copia de WoDW 3");
    control.registrar_copia("copia de WoDW 3", inicio);
    assert!(sistema.vaciar(), "vaciar desde fuera");
    assert!(!control.revisar_y_purgar(tras_plazo, &sistema));
    assert!(
        !control.esta_pendiente(),
        "sin texto no puede quedar pendiente"
    );
}
