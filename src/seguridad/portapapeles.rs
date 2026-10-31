//! Portapapeles efímero auto-vaciable (M4).
//!
//! Mitiga la fuga de URLs onion, credenciales o datos confidenciales copiados
//! desde WoDW, vaciando el portapapeles tras un plazo configurable
//! (15 segundos por defecto; `0` desactiva la función).
//!
//! Invariante de seguridad: únicamente vacía el portapapeles si su contenido
//! actual coincide exactamente con el último texto copiado desde WoDW (verificado
//! mediante huella criptográfica SHA3-256). Si el usuario o una aplicación
//! externa colocó otro contenido en el portapapeles entre medias, no se modifica.

use sha3::{Digest, Sha3_256};
use std::time::{Duration, Instant};

/// Abstracción del acceso al portapapeles del sistema operativo.
pub trait AccesoPortapapeles {
    /// Obtiene el texto actualmente contenido en el portapapeles.
    ///
    /// Devuelve texto vacío si el portapapeles se pudo abrir pero no contiene texto (vacío o
    /// con otro formato): la copia de WoDW ya no está y se olvida sin tocar nada. `None` queda
    /// solo para un portapapeles inaccesible en ese instante (ocupado por otro programa), que
    /// se vuelve a intentar en el fotograma siguiente.
    fn leer_texto(&self) -> Option<String>;
    /// Vacía el contenido del portapapeles. Devuelve `true` si la operación tuvo éxito.
    fn vaciar(&self) -> bool;
    /// Indica si este acceso puede leer y vaciar realmente el portapapeles. Si devuelve
    /// `false`, el control no mantiene copias pendientes (nunca podrían purgarse) y evita
    /// reintentos y registros por fotograma.
    fn disponible(&self) -> bool {
        true
    }
}

/// Control de temporización y huella para la purga efímera del portapapeles.
#[derive(Debug, Clone)]
pub struct ControlPortapapelesEfimero {
    /// Segundos tras los cuales se purga el portapapeles (0 = desactivado).
    segundos_purga: u64,
    /// Huella SHA3-256 del último texto copiado por WoDW.
    ultimo_hash_copiado: Option<[u8; 32]>,
    /// Marca de tiempo en la que se realizó la última copia.
    momento_copia: Option<Instant>,
}

impl ControlPortapapelesEfimero {
    /// Crea un nuevo controlador con el plazo de purga indicado en segundos.
    #[must_use]
    pub fn nuevo(segundos_purga: u64) -> Self {
        Self {
            segundos_purga,
            ultimo_hash_copiado: None,
            momento_copia: None,
        }
    }

    /// Registra un texto copiado por WoDW en el portapapeles.
    pub fn registrar_copia(&mut self, texto: &str, ahora: Instant) {
        if self.segundos_purga == 0 {
            return;
        }
        let hash = calcular_huella(texto);
        self.ultimo_hash_copiado = Some(hash);
        self.momento_copia = Some(ahora);
    }

    /// Comprueba si ha expirado el plazo y, en caso afirmativo, vacía el portapapeles
    /// si y solo si el contenido actual coincide con la huella registrada.
    ///
    /// Devuelve `true` si el portapapeles fue efectivamente vaciado.
    pub fn revisar_y_purgar<P: AccesoPortapapeles + ?Sized>(
        &mut self,
        ahora: Instant,
        portapapeles: &P,
    ) -> bool {
        if self.segundos_purga == 0 {
            return false;
        }
        let (Some(momento), Some(hash_esperado)) = (self.momento_copia, self.ultimo_hash_copiado)
        else {
            return false;
        };

        if ahora.duration_since(momento) < Duration::from_secs(self.segundos_purga) {
            return false;
        }

        self.ejecutar_purga_si_coincide(hash_esperado, portapapeles)
    }

    /// Ejecuta la purga inmediata del portapapeles (por ejemplo, ante el botón del pánico
    /// o el cierre de la aplicación), siempre que el contenido actual coincida con el copiado.
    pub fn purga_inmediata<P: AccesoPortapapeles + ?Sized>(&mut self, portapapeles: &P) -> bool {
        let Some(hash_esperado) = self.ultimo_hash_copiado else {
            return false;
        };
        self.ejecutar_purga_si_coincide(hash_esperado, portapapeles)
    }

    /// Limpia el estado interno tras una purga o reinicio.
    fn limpiar_estado(&mut self) {
        self.ultimo_hash_copiado = None;
        self.momento_copia = None;
    }

    /// Comprueba el contenido del portapapeles y lo vacía si coincide con la huella.
    fn ejecutar_purga_si_coincide<P: AccesoPortapapeles + ?Sized>(
        &mut self,
        hash_esperado: [u8; 32],
        portapapeles: &P,
    ) -> bool {
        // Sin acceso real (p. ej. Linux) la copia no puede purgarse jamás: se olvida en el acto
        // en lugar de quedar pendiente para siempre.
        if !portapapeles.disponible() {
            self.limpiar_estado();
            return false;
        }
        if let Some(texto_actual) = portapapeles.leer_texto() {
            let hash_actual = calcular_huella(&texto_actual);
            if hash_actual == hash_esperado {
                let ok = portapapeles.vaciar();
                self.limpiar_estado();
                return ok;
            }
            // Si el contenido ha cambiado externamente (texto distinto), olvidamos la copia para no seguir vigilando.
            self.limpiar_estado();
        }
        // Si no se pudo leer el texto en este instante (portapapeles bloqueado transitoriamente),
        // no limpiamos el estado para permitir reintento en el siguiente ciclo.
        false
    }

    /// Indica si hay una copia pendiente de expirar.
    #[must_use]
    pub fn esta_pendiente(&self) -> bool {
        self.momento_copia.is_some() && self.ultimo_hash_copiado.is_some()
    }
}

/// Calcula la huella SHA3-256 de un texto.
fn calcular_huella(texto: &str) -> [u8; 32] {
    let mut hasher = Sha3_256::new();
    hasher.update(texto.as_bytes());
    let resultado = hasher.finalize();
    let mut salida = [0u8; 32];
    salida.copy_from_slice(&resultado);
    salida
}

/// Implementación real del acceso al portapapeles del sistema operativo.
pub struct PortapapelesSistema;

#[cfg(target_os = "windows")]
impl AccesoPortapapeles for PortapapelesSistema {
    fn leer_texto(&self) -> Option<String> {
        use std::ffi::c_void;
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        };
        use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

        const CF_UNICODETEXT: u32 = 13;

        // SAFETY: Se interactúa con la API del portapapeles de Win32 siguiendo el contrato oficial:
        // 1. `OpenClipboard(0)` asocia el portapapeles a la tarea actual de forma exclusiva.
        // 2. Si `GetClipboardData` o `GlobalLock` devuelven puntero nulo, se aborta cerrando el portapapeles.
        // 3. Se comprueba el límite de `GlobalSize` para evitar desbordar el búfer de memoria asignado.
        // 4. Se asegura el desbloqueo con `GlobalUnlock` y el cierre garantizado con `CloseClipboard`.
        unsafe {
            if OpenClipboard(0 as HWND) == 0 {
                return None;
            }
            // Abierto y sin texto: la copia de WoDW ya no está (contrato de `leer_texto`).
            if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
                CloseClipboard();
                return Some(String::new());
            }
            let h_data = GetClipboardData(CF_UNICODETEXT);
            if h_data == 0 {
                CloseClipboard();
                return None;
            }
            let handle_ptr = h_data as *mut c_void;
            let tamano_bytes = GlobalSize(handle_ptr);
            if tamano_bytes < 2 {
                CloseClipboard();
                return None;
            }
            let ptr = GlobalLock(handle_ptr) as *const u16;
            if ptr.is_null() {
                CloseClipboard();
                return None;
            }

            // Acotamos el recorrido al tamaño real asignado por Windows para evitar desbordamientos
            let max_u16 = tamano_bytes / 2;
            let mut len = 0;
            while len < max_u16 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let texto = String::from_utf16_lossy(slice);

            GlobalUnlock(handle_ptr);
            CloseClipboard();
            Some(texto)
        }
    }

    fn vaciar(&self) -> bool {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard,
        };

        // SAFETY: Se abre el portapapeles con `OpenClipboard(0)` para la tarea actual,
        // se invoca `EmptyClipboard` para liberar los datos contenidos y se cierra siempre con `CloseClipboard`.
        unsafe {
            if OpenClipboard(0 as HWND) == 0 {
                return false;
            }
            let ok = EmptyClipboard() != 0;
            CloseClipboard();
            ok
        }
    }
}

/// Linux: portapapeles CLIPBOARD de X11 mediante `arboard`, el mismo acceso que usa la interfaz
/// (`egui-winit`) para copiar. En Wayland pasa por XWayland; sin servidor X no está disponible.
#[cfg(target_os = "linux")]
impl AccesoPortapapeles for PortapapelesSistema {
    fn disponible(&self) -> bool {
        arboard::Clipboard::new().is_ok()
    }

    fn leer_texto(&self) -> Option<String> {
        let mut portapapeles = arboard::Clipboard::new().ok()?;
        match portapapeles.get_text() {
            Ok(texto) => Some(texto),
            // Vacío o con otro formato: la copia de WoDW ya no está.
            Err(arboard::Error::ContentNotAvailable) => Some(String::new()),
            Err(error) => {
                tracing::debug!("portapapeles no accesible ahora: {error}");
                None
            }
        }
    }

    fn vaciar(&self) -> bool {
        arboard::Clipboard::new()
            .and_then(|mut portapapeles| portapapeles.clear())
            .is_ok()
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
impl AccesoPortapapeles for PortapapelesSistema {
    fn disponible(&self) -> bool {
        false
    }

    fn leer_texto(&self) -> Option<String> {
        tracing::info!("Acceso al portapapeles del sistema no implementado o no disponible en esta plataforma (operación no-op segura)");
        None
    }

    fn vaciar(&self) -> bool {
        tracing::info!("Vaciado del portapapeles del sistema no implementado o no disponible en esta plataforma (operación no-op segura)");
        false
    }
}
