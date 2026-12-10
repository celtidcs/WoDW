//! # Codificador PNG mínimo y Base64
//!
//! Lo justo para entregar una captura sin añadir dependencias: un PNG RGBA de 8 bits por canal
//! cuyos datos van en bloques DEFLATE «almacenados», sin comprimir, con sus sumas CRC-32 y
//! Adler-32 calculadas aquí. Ocupa más que un PNG comprimido, pero cualquier visor lo abre.
//!
//! Formatos: PNG según la especificación del W3C (<https://www.w3.org/TR/png/>), ZLIB según la
//! RFC 1950, DEFLATE según la RFC 1951 y Base64 según la RFC 4648.

/// Firma con la que empieza todo archivo PNG (especificación PNG, apartado 5.2).
const FIRMA_PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// Bits por canal de la imagen.
const BITS_POR_CANAL: u8 = 8;

/// Tipo de color RGBA en la cabecera IHDR (especificación PNG, apartado 11.2.2).
const TIPO_DE_COLOR_RGBA: u8 = 6;

/// Bytes por píxel en RGBA de 8 bits.
const BYTES_POR_PIXEL: usize = 4;

/// Filtro «ninguno» delante de cada fila (especificación PNG, apartado 9.2).
const FILTRO_NINGUNO: u8 = 0;

/// Cabecera ZLIB: método 8 (DEFLATE) con ventana de 32 KiB y nivel «el más rápido», elegida para
/// que `0x7801` sea múltiplo de 31, como exige la RFC 1950.
const CABECERA_ZLIB: [u8; 2] = [0x78, 0x01];

/// Lo más que cabe en un bloque DEFLATE almacenado: su longitud va en 16 bits (RFC 1951, 3.2.4).
const BLOQUE_ALMACENADO_MAXIMO: usize = 65_535;

/// Polinomio de la CRC-32 de PNG, en su forma invertida (especificación PNG, apartado 5.5).
const POLINOMIO_CRC32: u32 = 0xEDB8_8320;

/// Módulo de la suma Adler-32: el mayor primo menor que 2^16 (RFC 1950, apartado 9).
const MODULO_ADLER32: u32 = 65_521;

/// Alfabeto de Base64 (RFC 4648, tabla 1).
const ALFABETO_BASE64: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Codifica una imagen RGBA como PNG.
///
/// # Parámetros
/// - `ancho`, `alto`: tamaño en píxeles.
/// - `rgba`: los píxeles fila a fila, cuatro bytes cada uno.
///
/// # Devuelve
/// Los bytes del archivo PNG. Si `rgba` no mide `ancho × alto × 4`, lo que falte se rellena con
/// transparente y lo que sobre se ignora, para que el archivo siga siendo válido.
pub(crate) fn codificar_png(ancho: u32, alto: u32, rgba: &[u8]) -> Vec<u8> {
    let bytes_por_fila = ancho as usize * BYTES_POR_PIXEL;
    let mut crudo = Vec::with_capacity((bytes_por_fila + 1) * alto as usize);
    for fila in 0..alto as usize {
        crudo.push(FILTRO_NINGUNO);
        let inicio = fila * bytes_por_fila;
        for desplazamiento in 0..bytes_por_fila {
            crudo.push(rgba.get(inicio + desplazamiento).copied().unwrap_or(0));
        }
    }

    let mut cabecera = Vec::with_capacity(13);
    cabecera.extend_from_slice(&ancho.to_be_bytes());
    cabecera.extend_from_slice(&alto.to_be_bytes());
    // Profundidad, tipo de color, compresión 0, filtro 0 y sin entrelazado.
    cabecera.extend_from_slice(&[BITS_POR_CANAL, TIPO_DE_COLOR_RGBA, 0, 0, 0]);

    let mut png = FIRMA_PNG.to_vec();
    escribir_trozo(&mut png, b"IHDR", &cabecera);
    escribir_trozo(&mut png, b"IDAT", &zlib_almacenado(&crudo));
    escribir_trozo(&mut png, b"IEND", &[]);
    png
}

/// Añade un trozo PNG: longitud, tipo, datos y la CRC-32 de tipo y datos.
fn escribir_trozo(png: &mut Vec<u8>, tipo: &[u8; 4], datos: &[u8]) {
    png.extend_from_slice(&(datos.len() as u32).to_be_bytes());
    let mut con_tipo = tipo.to_vec();
    con_tipo.extend_from_slice(datos);
    png.extend_from_slice(&con_tipo);
    png.extend_from_slice(&crc32(&con_tipo).to_be_bytes());
}

/// Envuelve los datos en un flujo ZLIB de bloques DEFLATE almacenados.
pub(crate) fn zlib_almacenado(datos: &[u8]) -> Vec<u8> {
    let mut flujo = CABECERA_ZLIB.to_vec();
    let mut trozos = datos.chunks(BLOQUE_ALMACENADO_MAXIMO).peekable();
    if trozos.peek().is_none() {
        // Un flujo vacío sigue necesitando un bloque final.
        flujo.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(trozo) = trozos.next() {
        let es_el_ultimo = trozos.peek().is_none();
        flujo.push(u8::from(es_el_ultimo));
        let longitud = trozo.len() as u16;
        flujo.extend_from_slice(&longitud.to_le_bytes());
        flujo.extend_from_slice(&(!longitud).to_le_bytes());
        flujo.extend_from_slice(trozo);
    }
    flujo.extend_from_slice(&adler32(datos).to_be_bytes());
    flujo
}

/// CRC-32 de PNG y ZIP, calculada bit a bit.
pub(crate) fn crc32(datos: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in datos {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mascara = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (POLINOMIO_CRC32 & mascara);
        }
    }
    !crc
}

/// Suma Adler-32 de ZLIB.
pub(crate) fn adler32(datos: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    for byte in datos {
        a = (a + u32::from(*byte)) % MODULO_ADLER32;
        b = (b + a) % MODULO_ADLER32;
    }
    (b << 16) | a
}

/// Codifica bytes en Base64 con relleno.
pub(crate) fn base64(datos: &[u8]) -> String {
    let mut texto = String::with_capacity(datos.len().div_ceil(3) * 4);
    for grupo in datos.chunks(3) {
        let b = [
            grupo[0],
            grupo.get(1).copied().unwrap_or(0),
            grupo.get(2).copied().unwrap_or(0),
        ];
        let indices = [
            b[0] >> 2,
            ((b[0] & 0b11) << 4) | (b[1] >> 4),
            ((b[1] & 0b1111) << 2) | (b[2] >> 6),
            b[2] & 0b11_1111,
        ];
        for (posicion, indice) in indices.iter().enumerate() {
            if posicion <= grupo.len() {
                texto.push(char::from(ALFABETO_BASE64[usize::from(*indice)]));
            } else {
                texto.push('=');
            }
        }
    }
    texto
}
