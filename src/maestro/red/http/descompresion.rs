//! Descompresión del cuerpo de una respuesta (`Content-Encoding`).
//!
//! WoDW anuncia los mismos formatos que Tor Browser (`gzip, deflate, br,
//! zstd`) para no distinguirse de él. Los cuatro decodificadores están
//! escritos en Rust (`flate2` con `miniz_oxide`, `brotli-decompressor` y
//! `ruzstd`) y lo descomprimido nunca supera el límite del cuerpo: una «bomba»
//! de compresión se corta en cuanto lo rebasa, sin llegar a ocupar la memoria.

use super::respuesta::CabeceraRespuesta;
use crate::error::{ErrorApp, Resultado};
use std::io::Read;

/// Tamaño del búfer interno del decodificador brotli.
const BUFER_BROTLI: usize = 4096;

/// Codificación declarada por el servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codificacion {
    /// Sin comprimir (`identity` o sin cabecera).
    Identidad,
    /// `gzip`.
    Gzip,
    /// `deflate`: zlib según la norma, o deflate sin envoltorio, como acepta Firefox.
    Deflate,
    /// `br` (brotli).
    Brotli,
    /// `zstd`.
    Zstd,
}

/// Codificación de la respuesta. Solo se admite una, de las cuatro conocidas.
///
/// # Errors
/// [`ErrorApp::ProtocoloHttp`] si hay varias encadenadas o una desconocida.
pub(crate) fn codificacion(cabecera: &CabeceraRespuesta) -> Resultado<Codificacion> {
    let valores: Vec<String> = cabecera
        .valores("content-encoding")
        .flat_map(|v| v.split(','))
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "identity")
        .collect();
    match valores.as_slice() {
        [] => Ok(Codificacion::Identidad),
        [una] => match una.as_str() {
            "gzip" | "x-gzip" => Ok(Codificacion::Gzip),
            "deflate" => Ok(Codificacion::Deflate),
            "br" => Ok(Codificacion::Brotli),
            "zstd" => Ok(Codificacion::Zstd),
            otra => Err(ErrorApp::ProtocoloHttp(format!(
                "codificación del contenido no admitida: «{}»",
                otra.escape_debug()
            ))),
        },
        _ => Err(ErrorApp::ProtocoloHttp(
            "varias codificaciones del contenido encadenadas".to_string(),
        )),
    }
}

/// Descomprime `datos` sin pasar de `limite` bytes.
///
/// # Errors
/// [`ErrorApp::LimiteExcedido`] si lo descomprimido supera `limite` y
/// [`ErrorApp::ProtocoloHttp`] si los datos están dañados.
pub fn descomprimir(
    datos: Vec<u8>,
    codificacion: Codificacion,
    limite: usize,
) -> Resultado<Vec<u8>> {
    match codificacion {
        Codificacion::Identidad => Ok(datos),
        Codificacion::Gzip => leer_acotado(flate2::read::GzDecoder::new(datos.as_slice()), limite),
        Codificacion::Deflate => {
            // Primero zlib (la norma); si la cabecera no lo es, deflate sin envoltorio.
            match leer_acotado(flate2::read::ZlibDecoder::new(datos.as_slice()), limite) {
                Err(ErrorApp::ProtocoloHttp(_)) => {
                    leer_acotado(flate2::read::DeflateDecoder::new(datos.as_slice()), limite)
                }
                otro => otro,
            }
        }
        Codificacion::Brotli => leer_acotado(
            brotli_decompressor::Decompressor::new(datos.as_slice(), BUFER_BROTLI),
            limite,
        ),
        Codificacion::Zstd => {
            let decodificador = ruzstd::decoding::StreamingDecoder::new(datos.as_slice())
                .map_err(|e| dañado("zstd", &e.to_string()))?;
            leer_acotado(decodificador, limite)
        }
    }
}

/// Lee hasta `limite` bytes; si hay uno más, la respuesta lo excede.
fn leer_acotado(lector: impl Read, limite: usize) -> Resultado<Vec<u8>> {
    let mut salida = Vec::new();
    let maximo = u64::try_from(limite).unwrap_or(u64::MAX).saturating_add(1);
    lector
        .take(maximo)
        .read_to_end(&mut salida)
        .map_err(|e| dañado("cuerpo", &e.to_string()))?;
    if salida.len() > limite {
        return Err(ErrorApp::LimiteExcedido {
            recurso: "cuerpo HTTP descomprimido",
            limite,
        });
    }
    Ok(salida)
}

/// Error de datos comprimidos dañados.
fn dañado(formato: &str, detalle: &str) -> ErrorApp {
    ErrorApp::ProtocoloHttp(format!("contenido {formato} dañado: {detalle}"))
}
