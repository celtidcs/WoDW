//! # Lectura de las peticiones
//!
//! Convierte una línea de JSON en una [`Peticion`] tipada y rechaza en la frontera lo que no
//! tenga sentido: destinos ambiguos, teclas que no existen, números fuera de rango. Es lógica
//! pura, sin entrada ni salida: la línea llega ya leída.

use super::fallo::{CodigoDeFallo, Fallo};
use serde_json::{Map, Value};

/// Lo más que se puede avanzar de una vez, en fotogramas: un minuto a sesenta por segundo.
pub(crate) const FOTOGRAMAS_MAXIMOS_POR_PETICION: u32 = 3_600;

/// Lo más que se puede esperar de una vez, en segundos de reloj simulado.
///
/// Un minuto basta para cualquier animación, texto emergente o mensaje temporal de una interfaz,
/// y deja acotado el trabajo de una sola petición.
pub(crate) const SEGUNDOS_MAXIMOS_DE_ESPERA: f64 = 60.0;

/// Segundos que se mantiene el puntero quieto al pasar por encima si la petición no dice otros.
///
/// `egui` muestra el texto emergente tras `tooltip_delay`, que vale 0,5 s por omisión
/// (`egui::style::Interaction`); el doble deja margen para su animación de aparición.
pub(crate) const SEGUNDOS_POR_DEFECTO_AL_PASAR_POR_ENCIMA: f64 = 1.0;

/// Pasos intermedios de un arrastre si la petición no dice otros.
///
/// Diez movimientos bastan para que `egui` reconozca el gesto como arrastre y no como clic, y
/// para que lo que siga al puntero lo haga de forma continua.
pub(crate) const PASOS_POR_DEFECTO_DEL_ARRASTRE: u32 = 10;

/// Lo más que puede durar un arrastre, en pasos intermedios.
pub(crate) const PASOS_MAXIMOS_DEL_ARRASTRE: u32 = 600;

/// Lado mínimo de la pantalla simulada, en puntos. Por debajo, ninguna interfaz cabe.
pub(crate) const LADO_MINIMO_DE_LA_PANTALLA: f32 = 100.0;

/// Lado máximo de la pantalla simulada, en puntos: el ancho de una pantalla 4K.
///
/// Acota también la memoria de una captura, que guarda cuatro bytes por píxel.
pub(crate) const LADO_MAXIMO_DE_LA_PANTALLA: f32 = 3_840.0;

/// Una petición ya leída, con la referencia opcional que el cliente quiera ver repetida.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Peticion {
    /// Valor libre que la respuesta devuelve tal cual, para emparejar peticiones y respuestas.
    pub(crate) referencia: Option<Value>,
    /// Ventana sobre la que actúa la petición; sin ella, la ventana principal.
    pub(crate) ventana: Option<String>,
    /// Lo que se pide.
    pub(crate) orden: Orden,
}

/// Dónde actúa el puntero.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Destino {
    /// Un punto de la pantalla, en puntos de la interfaz.
    Punto(egui::Pos2),
    /// El centro del elemento de accesibilidad con ese identificador.
    Nodo(u64),
    /// El centro del primer elemento de accesibilidad cuya etiqueta es exactamente esta.
    Etiqueta(String),
    /// El centro del primer elemento de accesibilidad cuya etiqueta contiene este texto.
    EtiquetaQueContiene(String),
    /// El centro del primer texto pintado que contiene este texto.
    Texto(String),
}

/// Cuánto avanzar sin tocar la entrada.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Avance {
    /// Un número fijo de fotogramas.
    Fotogramas(u32),
    /// Hasta que la aplicación no tenga trabajos de fondo pendientes.
    HastaReposo,
}

/// Lo que se pide en una petición.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Orden {
    /// Solo devolver el estado del último fotograma.
    Estado,
    /// Pulsar y soltar un botón del ratón una o más veces seguidas.
    Clic {
        /// Dónde.
        destino: Destino,
        /// Qué botón.
        boton: egui::PointerButton,
        /// Cuántas pulsaciones seguidas: dos es un doble clic.
        veces: u8,
    },
    /// Llevar el puntero a un sitio, sin pulsar.
    MoverPuntero {
        /// Dónde.
        destino: Destino,
    },
    /// Llevar el puntero a un sitio y dejarlo quieto, para que salga el texto emergente.
    PasarPorEncima {
        /// Dónde.
        destino: Destino,
        /// Cuánto tiempo, en segundos del reloj simulado.
        segundos: f64,
    },
    /// Pulsar en un sitio, mover en varios pasos y soltar en otro.
    Arrastrar {
        /// Dónde se pulsa.
        desde: Destino,
        /// Dónde se suelta.
        hasta: Destino,
        /// Cuántos movimientos intermedios.
        pasos: u32,
        /// Con qué botón.
        boton: egui::PointerButton,
    },
    /// Pulsar y soltar una tecla con sus modificadores.
    Tecla {
        /// La tecla.
        tecla: egui::Key,
        /// Los modificadores que se mantienen pulsados.
        modificadores: egui::Modifiers,
    },
    /// Escribir texto, como lo entrega el sistema tras el teclado.
    Escribir {
        /// Lo escrito.
        texto: String,
    },
    /// Girar la rueda del ratón.
    Rueda {
        /// Dónde está el puntero al girarla; sin destino, donde estuviera.
        destino: Option<Destino>,
        /// Cuánto, en puntos de la interfaz.
        desplazamiento: egui::Vec2,
    },
    /// Cambiar el tamaño de la pantalla simulada.
    TamanoPantalla {
        /// El tamaño nuevo, en puntos.
        tamano: egui::Vec2,
    },
    /// Ejecutar fotogramas sin entrada.
    Avanzar(Avance),
    /// Dejar pasar tiempo del reloj simulado, fotograma a fotograma.
    Esperar {
        /// Cuántos segundos.
        segundos: f64,
    },
    /// Pintar la pantalla por software y devolverla como PNG.
    Captura {
        /// Ruta relativa a la carpeta autorizada donde dejarla; sin ella, va en la respuesta.
        archivo: Option<String>,
    },
    /// Pedir el cierre de una ventana, como al pulsar su botón de cierre.
    CerrarVentana,
    /// Terminar la sesión.
    Salir,
    /// Una acción que no es de la biblioteca, para la aplicación inspeccionada.
    Propia {
        /// El nombre de la acción.
        nombre: String,
        /// La petición entera, para que la aplicación lea sus campos.
        datos: Value,
    },
}

/// Lee una línea del protocolo.
///
/// # Parámetros
/// - `linea`: una línea de texto, sin el salto final.
///
/// # Errores
/// [`CodigoDeFallo::PeticionMalFormada`] si no es un objeto JSON con `accion`, y el código que
/// corresponda si un campo no es válido.
pub(crate) fn leer_peticion(linea: &str) -> Result<Peticion, Fallo> {
    let valor: Value = serde_json::from_str(linea).map_err(|error| {
        Fallo::nuevo(
            CodigoDeFallo::PeticionMalFormada,
            format!("la línea no es JSON: {error}"),
        )
    })?;
    let Value::Object(objeto) = &valor else {
        return Err(Fallo::nuevo(
            CodigoDeFallo::PeticionMalFormada,
            "la petición tiene que ser un objeto JSON",
        ));
    };
    let referencia = objeto.get("referencia").cloned();
    let ventana = texto_opcional(objeto, "ventana")?.map(str::to_string);
    let accion = texto_obligatorio(objeto, "accion")?;
    let orden = leer_orden(accion, objeto, &valor)?;
    Ok(Peticion {
        referencia,
        ventana,
        orden,
    })
}

/// Saca la referencia de una línea aunque la petición no sea válida, para repetirla en el fallo.
///
/// # Devuelve
/// El campo `referencia` si la línea es un objeto JSON que lo lleva.
pub(crate) fn referencia_de(linea: &str) -> Option<Value> {
    serde_json::from_str::<Value>(linea)
        .ok()?
        .get("referencia")
        .cloned()
}

/// Traduce el nombre de la acción y sus campos a una [`Orden`].
fn leer_orden(accion: &str, objeto: &Map<String, Value>, valor: &Value) -> Result<Orden, Fallo> {
    let orden = match accion {
        "estado" => Orden::Estado,
        "clic" => clic(objeto, egui::PointerButton::Primary, 1)?,
        "doble_clic" => clic(objeto, egui::PointerButton::Primary, 2)?,
        "clic_derecho" => clic(objeto, egui::PointerButton::Secondary, 1)?,
        "clic_central" => clic(objeto, egui::PointerButton::Middle, 1)?,
        "mover_puntero" => Orden::MoverPuntero {
            destino: leer_destino(objeto)?,
        },
        "pasar_por_encima" => Orden::PasarPorEncima {
            destino: leer_destino(objeto)?,
            segundos: segundos_opcionales(objeto, SEGUNDOS_POR_DEFECTO_AL_PASAR_POR_ENCIMA)?,
        },
        "arrastrar" => arrastre(objeto)?,
        "tecla" => Orden::Tecla {
            tecla: leer_tecla(texto_obligatorio(objeto, "tecla")?)?,
            modificadores: leer_modificadores(objeto.get("modificadores"))?,
        },
        "escribir" => Orden::Escribir {
            texto: texto_obligatorio(objeto, "texto")?.to_string(),
        },
        "rueda" => Orden::Rueda {
            destino: leer_destino_opcional(objeto)?,
            desplazamiento: egui::vec2(
                numero_opcional(objeto, "dx", 0.0)? as f32,
                numero_opcional(objeto, "dy", 0.0)? as f32,
            ),
        },
        "tamano_pantalla" => Orden::TamanoPantalla {
            tamano: egui::vec2(lado(objeto, "ancho")?, lado(objeto, "alto")?),
        },
        "avanzar" => Orden::Avanzar(avance(objeto)?),
        "esperar" => Orden::Esperar {
            segundos: segundos_obligatorios(objeto)?,
        },
        "captura" => Orden::Captura {
            archivo: texto_opcional(objeto, "archivo")?.map(str::to_string),
        },
        "cerrar_ventana" => Orden::CerrarVentana,
        "salir" => Orden::Salir,
        otra => Orden::Propia {
            nombre: otra.to_string(),
            datos: valor.clone(),
        },
    };
    Ok(orden)
}

/// Un clic con el botón y las veces dados.
fn clic(
    objeto: &Map<String, Value>,
    boton: egui::PointerButton,
    veces: u8,
) -> Result<Orden, Fallo> {
    Ok(Orden::Clic {
        destino: leer_destino(objeto)?,
        boton,
        veces,
    })
}

/// Un arrastre: `desde` y `hasta` son objetos con la forma de un destino.
fn arrastre(objeto: &Map<String, Value>) -> Result<Orden, Fallo> {
    let desde = leer_destino(subobjeto(objeto, "desde")?)?;
    let hasta = leer_destino(subobjeto(objeto, "hasta")?)?;
    let pasos = match objeto.get("pasos") {
        None => PASOS_POR_DEFECTO_DEL_ARRASTRE,
        Some(valor) => entero_en_rango(valor, "pasos", 1, PASOS_MAXIMOS_DEL_ARRASTRE)?,
    };
    let boton = match texto_opcional(objeto, "boton")? {
        None | Some("primario") => egui::PointerButton::Primary,
        Some("secundario") => egui::PointerButton::Secondary,
        Some("central") => egui::PointerButton::Middle,
        Some(otro) => {
            return Err(Fallo::nuevo(
                CodigoDeFallo::ValorFueraDeRango,
                format!("botón «{otro}»: se admiten primario, secundario y central"),
            ))
        }
    };
    Ok(Orden::Arrastrar {
        desde,
        hasta,
        pasos,
        boton,
    })
}

/// Un avance por número de fotogramas o hasta el reposo.
fn avance(objeto: &Map<String, Value>) -> Result<Avance, Fallo> {
    let hasta_reposo = objeto
        .get("hasta_reposo")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    match (objeto.get("fotogramas"), hasta_reposo) {
        (Some(_), true) => Err(Fallo::nuevo(
            CodigoDeFallo::PeticionMalFormada,
            "«avanzar» lleva «fotogramas» o «hasta_reposo», no los dos",
        )),
        (None, true) => Ok(Avance::HastaReposo),
        (None, false) => Ok(Avance::Fotogramas(1)),
        (Some(valor), false) => Ok(Avance::Fotogramas(entero_en_rango(
            valor,
            "fotogramas",
            1,
            FOTOGRAMAS_MAXIMOS_POR_PETICION,
        )?)),
    }
}

/// Lee un destino: exactamente una de las formas `x`+`y`, `id`, `etiqueta`, `etiqueta_contiene`
/// o `texto`.
///
/// # Errores
/// [`CodigoDeFallo::DestinoNoValido`] si no hay ninguna forma o hay más de una.
pub(crate) fn leer_destino(objeto: &Map<String, Value>) -> Result<Destino, Fallo> {
    leer_destino_opcional(objeto)?.ok_or_else(|| {
        Fallo::nuevo(
            CodigoDeFallo::DestinoNoValido,
            "falta el destino: x e y, id, etiqueta, etiqueta_contiene o texto",
        )
    })
}

/// Como [`leer_destino`], pero sin destino devuelve `None` en lugar de un fallo.
fn leer_destino_opcional(objeto: &Map<String, Value>) -> Result<Option<Destino>, Fallo> {
    let mut formas = Vec::new();
    if objeto.contains_key("x") || objeto.contains_key("y") {
        let x = numero_obligatorio(objeto, "x")? as f32;
        let y = numero_obligatorio(objeto, "y")? as f32;
        formas.push(Destino::Punto(egui::pos2(x, y)));
    }
    if let Some(valor) = objeto.get("id") {
        let id = valor.as_u64().ok_or_else(|| {
            Fallo::nuevo(
                CodigoDeFallo::DestinoNoValido,
                "«id» tiene que ser un entero sin signo",
            )
        })?;
        formas.push(Destino::Nodo(id));
    }
    if let Some(etiqueta) = texto_opcional(objeto, "etiqueta")? {
        formas.push(Destino::Etiqueta(etiqueta.to_string()));
    }
    if let Some(parte) = texto_opcional(objeto, "etiqueta_contiene")? {
        formas.push(Destino::EtiquetaQueContiene(parte.to_string()));
    }
    if let Some(texto) = texto_opcional(objeto, "texto")? {
        formas.push(Destino::Texto(texto.to_string()));
    }
    if formas.len() > 1 {
        return Err(Fallo::nuevo(
            CodigoDeFallo::DestinoNoValido,
            "el destino mezcla varias formas; usa solo una",
        ));
    }
    Ok(formas.pop())
}

/// Traduce el nombre de una tecla con los nombres de `egui::Key::from_name`.
///
/// # Errores
/// [`CodigoDeFallo::TeclaDesconocida`] si `egui` no conoce el nombre.
pub(crate) fn leer_tecla(nombre: &str) -> Result<egui::Key, Fallo> {
    egui::Key::from_name(nombre).ok_or_else(|| {
        Fallo::nuevo(
            CodigoDeFallo::TeclaDesconocida,
            format!("«{nombre}» no es un nombre de egui::Key (por ejemplo Tab, Enter, A, F2)"),
        )
    })
}

/// Lee la lista de modificadores: `ctrl`, `shift`, `alt` y `comando`.
///
/// `ctrl` y `comando` encienden los dos campos de `egui::Modifiers`: en Windows y en Linux el
/// «comando» de `egui` es la tecla Ctrl, y los atajos de las aplicaciones miran uno u otro.
///
/// # Errores
/// [`CodigoDeFallo::ModificadorDesconocido`] con un nombre que no es ninguno de esos.
pub(crate) fn leer_modificadores(valor: Option<&Value>) -> Result<egui::Modifiers, Fallo> {
    let mut modificadores = egui::Modifiers::default();
    let Some(valor) = valor else {
        return Ok(modificadores);
    };
    let lista = valor.as_array().ok_or_else(|| {
        Fallo::nuevo(
            CodigoDeFallo::PeticionMalFormada,
            "«modificadores» tiene que ser una lista de textos",
        )
    })?;
    for elemento in lista {
        match elemento.as_str() {
            Some("ctrl" | "control" | "comando" | "command") => {
                modificadores.ctrl = true;
                modificadores.command = true;
            }
            Some("shift" | "mayusculas") => modificadores.shift = true,
            Some("alt") => modificadores.alt = true,
            _ => {
                return Err(Fallo::nuevo(
                    CodigoDeFallo::ModificadorDesconocido,
                    format!("modificador {elemento}: se admiten ctrl, shift, alt y comando"),
                ))
            }
        }
    }
    Ok(modificadores)
}

/// Un campo que tiene que ser un objeto.
fn subobjeto<'a>(
    objeto: &'a Map<String, Value>,
    campo: &str,
) -> Result<&'a Map<String, Value>, Fallo> {
    objeto.get(campo).and_then(Value::as_object).ok_or_else(|| {
        Fallo::nuevo(
            CodigoDeFallo::DestinoNoValido,
            format!("falta «{campo}», que tiene que ser un objeto con un destino"),
        )
    })
}

/// Un campo de texto obligatorio.
fn texto_obligatorio<'a>(objeto: &'a Map<String, Value>, campo: &str) -> Result<&'a str, Fallo> {
    texto_opcional(objeto, campo)?.ok_or_else(|| {
        Fallo::nuevo(
            CodigoDeFallo::PeticionMalFormada,
            format!("falta el campo de texto «{campo}»"),
        )
    })
}

/// Un campo de texto opcional; presente con otro tipo es un fallo.
fn texto_opcional<'a>(
    objeto: &'a Map<String, Value>,
    campo: &str,
) -> Result<Option<&'a str>, Fallo> {
    match objeto.get(campo) {
        None => Ok(None),
        Some(Value::String(texto)) => Ok(Some(texto.as_str())),
        Some(_) => Err(Fallo::nuevo(
            CodigoDeFallo::PeticionMalFormada,
            format!("«{campo}» tiene que ser un texto"),
        )),
    }
}

/// Un número finito obligatorio.
fn numero_obligatorio(objeto: &Map<String, Value>, campo: &str) -> Result<f64, Fallo> {
    let numero = objeto.get(campo).and_then(Value::as_f64).ok_or_else(|| {
        Fallo::nuevo(
            CodigoDeFallo::PeticionMalFormada,
            format!("falta el número «{campo}»"),
        )
    })?;
    if !numero.is_finite() {
        return Err(Fallo::nuevo(
            CodigoDeFallo::ValorFueraDeRango,
            format!("«{campo}» no es un número finito"),
        ));
    }
    Ok(numero)
}

/// Un número finito opcional, con su valor por defecto.
fn numero_opcional(objeto: &Map<String, Value>, campo: &str, defecto: f64) -> Result<f64, Fallo> {
    if objeto.contains_key(campo) {
        numero_obligatorio(objeto, campo)
    } else {
        Ok(defecto)
    }
}

/// El lado de la pantalla simulada, dentro de sus límites.
fn lado(objeto: &Map<String, Value>, campo: &str) -> Result<f32, Fallo> {
    let lado = numero_obligatorio(objeto, campo)? as f32;
    if !(LADO_MINIMO_DE_LA_PANTALLA..=LADO_MAXIMO_DE_LA_PANTALLA).contains(&lado) {
        return Err(Fallo::nuevo(
            CodigoDeFallo::ValorFueraDeRango,
            format!(
                "«{campo}» = {lado}: tiene que estar entre {LADO_MINIMO_DE_LA_PANTALLA} y \
                 {LADO_MAXIMO_DE_LA_PANTALLA}"
            ),
        ));
    }
    Ok(lado)
}

/// Los segundos obligatorios de una espera.
fn segundos_obligatorios(objeto: &Map<String, Value>) -> Result<f64, Fallo> {
    segundos_en_rango(numero_obligatorio(objeto, "segundos")?)
}

/// Los segundos opcionales de una espera, con su valor por defecto.
fn segundos_opcionales(objeto: &Map<String, Value>, defecto: f64) -> Result<f64, Fallo> {
    segundos_en_rango(numero_opcional(objeto, "segundos", defecto)?)
}

/// Comprueba que una espera no es negativa ni pasa del tope.
fn segundos_en_rango(segundos: f64) -> Result<f64, Fallo> {
    if !(0.0..=SEGUNDOS_MAXIMOS_DE_ESPERA).contains(&segundos) {
        return Err(Fallo::nuevo(
            CodigoDeFallo::ValorFueraDeRango,
            format!("{segundos} s: la espera va de 0 a {SEGUNDOS_MAXIMOS_DE_ESPERA} s"),
        ));
    }
    Ok(segundos)
}

/// Un entero dentro de un intervalo cerrado.
fn entero_en_rango(valor: &Value, campo: &str, minimo: u32, maximo: u32) -> Result<u32, Fallo> {
    valor
        .as_u64()
        .and_then(|numero| u32::try_from(numero).ok())
        .filter(|numero| (minimo..=maximo).contains(numero))
        .ok_or_else(|| {
            Fallo::nuevo(
                CodigoDeFallo::ValorFueraDeRango,
                format!("«{campo}» tiene que ser un entero entre {minimo} y {maximo}"),
            )
        })
}
