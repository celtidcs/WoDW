//! Barreras: WoDW descomprime las respuestas que Tor Browser
//! acepta (gzip, deflate, br, zstd) y rechaza las «bombas» de compresión: lo
//! descomprimido nunca supera el límite del cuerpo. Sin red: un servidor falso
//! sobre un flujo en memoria.

use std::io::Write;
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};
use wodw::configuracion::ConfiguracionRedHttp;
use wodw::error::ErrorApp;
use wodw::maestro::red::http::ejecutar_peticion_en_flujo;
use wodw::maestro::red::PeticionHttp;

const PAGINA: &[u8] =
    b"<!doctype html><title>Hola</title><p>Texto de prueba repetido, repetido, repetido.</p>";

fn gzip(datos: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(datos).expect("gzip");
    e.finish().expect("gzip")
}

fn zlib(datos: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(datos).expect("zlib");
    e.finish().expect("zlib")
}

fn deflate_crudo(datos: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(datos).expect("deflate");
    e.finish().expect("deflate")
}

fn brotli(datos: &[u8]) -> Vec<u8> {
    let mut salida = Vec::new();
    let mut e = brotli::CompressorWriter::new(&mut salida, 4096, 5, 22);
    e.write_all(datos).expect("br");
    drop(e);
    salida
}

fn zstd(datos: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(datos, ruzstd::encoding::CompressionLevel::Fastest)
}

/// Sirve una respuesta con `Content-Encoding: codificacion` y `cuerpo`, y
/// devuelve lo que WoDW entrega como cuerpo (o su error).
async fn pedir(
    codificacion: &str,
    cuerpo: Vec<u8>,
    red: &ConfiguracionRedHttp,
) -> Result<Vec<u8>, ErrorApp> {
    let (mut cliente, mut servidor) = duplex(1 << 22);
    let cabecera = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Encoding: {codificacion}\r\nContent-Length: {}\r\n\r\n",
        cuerpo.len()
    );
    let servir = tokio::spawn(async move {
        let mut peticion = vec![0u8; 4096];
        let _ = servidor.read(&mut peticion).await;
        let _ = servidor.write_all(cabecera.as_bytes()).await;
        let _ = servidor.write_all(&cuerpo).await;
    });
    let peticion = PeticionHttp::get("a.onion", 80, "/").expect("petición");
    let r = ejecutar_peticion_en_flujo(&mut cliente, &peticion, red).await;
    let _ = servir.await;
    r.map(|r| r.cuerpo().to_vec())
}

fn red() -> ConfiguracionRedHttp {
    ConfiguracionRedHttp {
        jitter_min_ms: 0,
        jitter_max_ms: 0,
        ..Default::default()
    }
}

#[tokio::test]
async fn se_descomprimen_los_cuatro_formatos_de_tor_browser() {
    for (nombre, cuerpo) in [
        ("gzip", gzip(PAGINA)),
        ("deflate", zlib(PAGINA)),
        ("deflate", deflate_crudo(PAGINA)),
        ("br", brotli(PAGINA)),
        ("zstd", zstd(PAGINA)),
        ("identity", PAGINA.to_vec()),
    ] {
        assert_ne!(
            nombre != "identity",
            cuerpo == PAGINA,
            "{nombre}: control de que va comprimido"
        );
        let r = pedir(nombre, cuerpo, &red()).await;
        assert_eq!(r.as_deref().ok(), Some(PAGINA), "{nombre}: {r:?}");
    }
}

#[tokio::test]
async fn una_bomba_de_compresion_se_rechaza() {
    let mut red = red();
    red.limite_cuerpo_bytes = 1 << 20;
    // 64 MiB de ceros caben en unos pocos KiB comprimidos.
    let ceros = vec![0u8; 64 << 20];
    for (nombre, cuerpo) in [
        ("gzip", gzip(&ceros)),
        ("br", brotli(&ceros)),
        ("zstd", zstd(&ceros)),
    ] {
        assert!(
            cuerpo.len() < red.limite_cuerpo_bytes,
            "{nombre}: la bomba cabe comprimida"
        );
        let r = pedir(nombre, cuerpo, &red).await;
        assert!(
            matches!(r, Err(ErrorApp::LimiteExcedido { .. })),
            "{nombre}: {:?}",
            r.map(|c| c.len())
        );
    }
}

#[tokio::test]
async fn codificaciones_desconocidas_o_encadenadas_se_rechazan() {
    for codificacion in ["compress", "gzip, br", "x-desconocida"] {
        let r = pedir(codificacion, gzip(PAGINA), &red()).await;
        assert!(r.is_err(), "{codificacion} debería rechazarse");
    }
}

#[tokio::test]
async fn un_cuerpo_corrupto_da_error_y_no_panico() {
    let mut roto = gzip(PAGINA);
    let mitad = roto.len() / 2;
    roto[mitad] ^= 0xFF;
    roto.truncate(roto.len() - 4);
    assert!(pedir("gzip", roto, &red()).await.is_err());
}

/// Marco zstd hecho a mano (RFC 8878) con un solo bloque comprimido: `secuencias` veces un
/// literal `b'a'` seguido de una coincidencia de `longitud` bytes a distancia 1 (repite la `a`).
/// Cada coincidencia usa el código de longitud 52 (base 65 539 más 16 bits extra), y las tres
/// tablas van en modo RLE, así que el flujo de bits solo lleva esos 16 bits por secuencia.
fn zstd_bloque_unico(secuencias: u8, longitud: u32) -> Vec<u8> {
    const BASE_CODIGO_52: u32 = 65_539;
    let extra = u16::try_from(longitud - BASE_CODIGO_52).expect("longitud del código 52");
    assert!(secuencias < 32, "cabeceras de un byte");
    let mut bloque = vec![secuencias << 3]; // literales crudos, tamaño en 5 bits
    bloque.extend(std::iter::repeat_n(b'a', usize::from(secuencias)));
    bloque.push(secuencias); // número de secuencias
    bloque.extend([0x54, 1, 0, 52]); // LL, OF y ML en RLE: códigos 1, 0 (repetida 1) y 52
    for _ in 0..secuencias {
        bloque.extend(extra.to_le_bytes()); // todos iguales: el orden de lectura no importa
    }
    bloque.push(1); // bit centinela del flujo inverso
    let tamano = u32::try_from(bloque.len()).expect("tamaño");
    let mut marco = vec![0x28, 0xB5, 0x2F, 0xFD, 0x00, 0x38]; // magia; ventana de 128 KiB
    marco.extend(&((tamano << 3) | (2 << 1) | 1).to_le_bytes()[..3]); // último, comprimido
    marco.extend(bloque);
    marco
}

#[tokio::test]
async fn un_bloque_zstd_que_se_expande_por_encima_de_su_maximo_se_rechaza() {
    // RUSTSEC-2026-0344: ruzstd < 0.9.1 no comprobaba lo que se expande un bloque, y unos
    // pocos bytes pedían gigabytes de memoria de golpe, antes de que WoDW pudiera cortar.
    const MAXIMO_BLOQUE: usize = 128 << 10;
    let mut red = red();
    red.limite_cuerpo_bytes = 16 << 20; // holgado: que no lo tape el límite propio de WoDW

    // Calibración: el mismo marco, dentro del máximo, se descomprime bien.
    let valido = zstd_bloque_unico(1, 65_539);
    let r = pedir("zstd", valido, &red).await;
    assert_eq!(
        r.as_deref().ok(),
        Some(&vec![b'a'; 65_540][..]),
        "{:?}",
        r.as_ref().map(Vec::len)
    );

    let bomba = zstd_bloque_unico(16, 131_074);
    assert!(bomba.len() < 100 && 16 * 131_075 > MAXIMO_BLOQUE);
    let r = pedir("zstd", bomba, &red).await;
    assert!(
        matches!(r, Err(ErrorApp::ProtocoloHttp(_))),
        "{:?}",
        r.map(|c| c.len())
    );
}
