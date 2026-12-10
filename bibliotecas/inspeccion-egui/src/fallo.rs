//! # Fallos del protocolo de inspección
//!
//! Todo lo que puede salir mal al atender una petición se describe con un [`Fallo`]: un código
//! estable, que es lo que debe mirar el programa que inspecciona, y un detalle técnico en
//! castellano fijo para quien lea el registro. Ninguno de los dos lo ve la persona usuaria de la
//! aplicación inspeccionada, así que no se traducen ni pasan por los textos de la interfaz.

/// Clase de fallo, con un nombre estable que forma parte del protocolo.
///
/// Los nombres de [`Self::como_texto`] son contrato: un agente decide qué hacer según ellos, así
/// que no se cambian aunque se reescriba el detalle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodigoDeFallo {
    /// La línea no es JSON, no es un objeto o le falta un campo obligatorio.
    PeticionMalFormada,
    /// Ni la biblioteca ni la aplicación conocen la acción pedida.
    AccionDesconocida,
    /// El destino del puntero falta, es ambiguo o mezcla varias formas.
    DestinoNoValido,
    /// El destino nombra un elemento que no está en el último fotograma.
    ElementoNoEncontrado,
    /// El nombre de tecla no es uno de los de `egui::Key`.
    TeclaDesconocida,
    /// Un modificador de teclado que no se reconoce.
    ModificadorDesconocido,
    /// Un número fuera del intervalo admitido o no finito.
    ValorFueraDeRango,
    /// Una ruta que saldría de la carpeta autorizada o que no es relativa.
    RutaNoPermitida,
    /// Una ruta relativa válida que no existe.
    RutaInexistente,
    /// No se pudo escribir un archivo dentro de la carpeta autorizada.
    EscrituraFallida,
    /// Los argumentos con los que se lanzó el proceso no son válidos.
    ArgumentosNoValidos,
    /// Los trabajos de fondo no terminaron dentro del tope de espera.
    TiempoAgotado,
    /// La aplicación entiende la acción pero ahora no puede hacerla.
    AccionRechazada,
    /// El control existe, pero no se ve ninguna parte de él ni se pudo desplazar a la vista.
    ElementoFueraDeLaVista,
    /// La ventana pedida no está abierta en el último fotograma.
    VentanaNoEncontrada,
}

impl CodigoDeFallo {
    /// El nombre estable del código, tal como viaja en la respuesta.
    pub fn como_texto(self) -> &'static str {
        match self {
            Self::PeticionMalFormada => "peticion_mal_formada",
            Self::AccionDesconocida => "accion_desconocida",
            Self::DestinoNoValido => "destino_no_valido",
            Self::ElementoNoEncontrado => "elemento_no_encontrado",
            Self::TeclaDesconocida => "tecla_desconocida",
            Self::ModificadorDesconocido => "modificador_desconocido",
            Self::ValorFueraDeRango => "valor_fuera_de_rango",
            Self::RutaNoPermitida => "ruta_no_permitida",
            Self::RutaInexistente => "ruta_inexistente",
            Self::EscrituraFallida => "escritura_fallida",
            Self::ArgumentosNoValidos => "argumentos_no_validos",
            Self::TiempoAgotado => "tiempo_agotado",
            Self::AccionRechazada => "accion_rechazada",
            Self::ElementoFueraDeLaVista => "elemento_fuera_de_la_vista",
            Self::VentanaNoEncontrada => "ventana_no_encontrada",
        }
    }
}

/// Un fallo al atender una petición: su código estable y el detalle técnico.
///
/// Invariante: el detalle nunca está vacío, para que el registro diga siempre qué pasó.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fallo {
    /// Qué clase de fallo es.
    codigo: CodigoDeFallo,
    /// Explicación técnica en castellano fijo.
    detalle: String,
}

impl Fallo {
    /// Crea un fallo con su código y su detalle.
    ///
    /// # Parámetros
    /// - `codigo`: la clase de fallo.
    /// - `detalle`: qué pasó, con el dato concreto que lo provocó.
    pub fn nuevo(codigo: CodigoDeFallo, detalle: impl Into<String>) -> Self {
        let detalle = detalle.into();
        let detalle = if detalle.trim().is_empty() {
            codigo.como_texto().to_string()
        } else {
            detalle
        };
        Self { codigo, detalle }
    }

    /// La clase del fallo. Solo la consultan las pruebas: el protocolo la lleva en [`Self::a_json`].
    pub fn codigo(&self) -> CodigoDeFallo {
        self.codigo
    }

    /// El fallo como objeto JSON `{"codigo": ..., "detalle": ...}`.
    pub fn a_json(&self) -> serde_json::Value {
        serde_json::json!({
            "codigo": self.codigo.como_texto(),
            "detalle": self.detalle,
        })
    }
}
