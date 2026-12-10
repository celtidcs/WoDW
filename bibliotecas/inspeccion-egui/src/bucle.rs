//! # El bucle de entrada y salida
//!
//! La única parte de la inspección que lee y escribe el protocolo: una petición JSON por línea en
//! la entrada, una respuesta JSON por línea en la salida, hasta que la entrada se cierra o se pide
//! salir. Es genérico sobre los flujos para poder probarlo con memoria en lugar de con la consola.

use super::{AplicacionInspeccionable, Sesion};
use std::io::{BufRead, Write};

/// Atiende peticiones hasta el final de la entrada o hasta que se pida salir.
///
/// Una línea en blanco se ignora. Una línea con bytes que no son UTF-8 se lee con sustituciones
/// y recibe su respuesta de fallo, como cualquier otra petición mal formada: el proceso no cae.
///
/// # Errores
/// Solo los de leer la entrada o escribir la salida.
pub fn atender<A, L, E>(
    mut entrada: L,
    mut salida: E,
    sesion: &mut Sesion<A>,
) -> std::io::Result<()>
where
    A: AplicacionInspeccionable,
    L: BufRead,
    E: Write,
{
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        if entrada.read_until(b'\n', &mut bytes)? == 0 {
            return Ok(());
        }
        let linea = String::from_utf8_lossy(&bytes);
        let linea = linea.trim();
        if linea.is_empty() {
            continue;
        }
        let respuesta = sesion.atender(linea);
        writeln!(salida, "{respuesta}")?;
        salida.flush()?;
        if sesion.terminada() {
            return Ok(());
        }
    }
}
