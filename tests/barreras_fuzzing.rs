//! Barreras de seguridad: fuzzing determinista de lectores de entrada (M5).
//!
//! Comprueba con 2.500 entradas deterministas que los analizadores de datos no confiables
//! procedentes de la red Tor (documentos HTML, imágenes de todos los formatos,
//! flujos HTTP comprimidos y chunked, audio, vídeo, texto y configuraciones)
//! no provocan pánicos (`panic!`), desbordamientos de pila o estados inconsistentes
//! ante entradas maliciosas, truncadas o mutadas.
//!
//! Las pruebas son 100% reproducibles y deterministas, utilizando un generador
//! pseudoaleatorio con semillas fijas y constantes de iteraciones acotadas (2.500 en total).

use rand::rngs::StdRng;
use rand::{Rng, RngCore, SeedableRng};
use std::panic::catch_unwind;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};
use wodw::configuracion::{
    ConfiguracionRedHttp, ConfiguracionSeguridad, ConfiguracionWodw, ConfiguracionWorker,
};
use wodw::ipc::mensajes::FormatoImagen;
use wodw::maestro::red::http::descompresion::{descomprimir, Codificacion};
use wodw::maestro::red::http::{ejecutar_peticion_en_flujo, PeticionHttp};
use wodw::seguridad::gemelas::{buscar_gemela, DireccionVerificada};
use wodw::seguridad::texto::limpiar_texto;
use wodw::worker::html::{sanitizar_html, LimitesHtml};
use wodw::worker::imagen::decodificar_imagen;
use wodw::worker::medios::contenedor::Contenedor;
use wodw::worker::medios::{fuente_audio, fuente_video};

/// Semilla fija determinista para reproducibilidad estricta.
pub const SEMILLA_FUZZ: u64 = 0x5EED_0D00_0300;

/// Número exacto de iteraciones para pruebas de parsers livianos.
pub const ITERACIONES_FUZZING_HTML: usize = 500;
pub const ITERACIONES_FUZZING_TEXTO: usize = 500;
pub const ITERACIONES_FUZZING_GEMELAS: usize = 500;

/// Número exacto de iteraciones para parsers estructurados y de red.
pub const ITERACIONES_FUZZING_IMAGENES: usize = 200;
pub const ITERACIONES_FUZZING_DESCOMPRESION: usize = 200;
pub const ITERACIONES_FUZZING_CONFIGURACION: usize = 200;
pub const ITERACIONES_FUZZING_HTTP: usize = 200;

/// Número exacto de iteraciones para demuxers y decodificadores de medios pesados.
pub const ITERACIONES_FUZZING_AUDIO: usize = 100;
pub const ITERACIONES_FUZZING_VIDEO: usize = 100;

// Muestras canónicas mínimas válidas para sembrar los arneses de decodificación
const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0x63,
    0x34, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

const GIF_1X1: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";

const JPEG_1X1: &[u8] = &[
    0xff, 0xd8, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x03, 0x02, 0x02, 0x03, 0x02, 0x02, 0x03, 0x03, 0x03,
    0x03, 0x04, 0x06, 0x04, 0x04, 0x04, 0x04, 0x04, 0x08, 0x06, 0x06, 0x05, 0x06, 0x09, 0x08, 0x0a,
    0x0a, 0x09, 0x08, 0x09, 0x09, 0x0a, 0x0c, 0x0f, 0x0c, 0x0a, 0x0b, 0x0e, 0x0b, 0x09, 0x09, 0x0d,
    0x11, 0x0d, 0x0e, 0x0f, 0x10, 0x10, 0x11, 0x10, 0x0a, 0x0c, 0x12, 0x13, 0x12, 0x10, 0x13, 0x0f,
    0x10, 0x10, 0x10, 0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01, 0x01, 0x11, 0x00,
    0xff, 0xc4, 0x00, 0x14, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x09, 0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00, 0x7f,
    0x00, 0xff, 0xd9,
];

const WEBP_1X1: &[u8] = &[
    0x52, 0x49, 0x46, 0x46, 0x1a, 0x00, 0x00, 0x00, 0x57, 0x45, 0x42, 0x50, 0x56, 0x50, 0x38, 0x4c,
    0x0e, 0x00, 0x00, 0x00, 0x2f, 0x00, 0x00, 0x00, 0x10, 0x07, 0x10, 0x11, 0x11, 0x88, 0x88, 0xfe,
    0x07, 0x00,
];

const AVIF_SAMPLE: &[u8] = include_bytes!("datos/imagen.avif");

const BMP_1X1: &[u8] = &[
    0x42, 0x4d, 0x3a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x36, 0x00, 0x00, 0x00, 0x28, 0x00,
    0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x18, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const ICO_1X1: &[u8] = &[
    0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x20, 0x00, 0x30, 0x00,
    0x00, 0x00, 0x16, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x02, 0x00,
    0x00, 0x00, 0x01, 0x00, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const QOI_1X1: &[u8] = b"qoif\x00\x00\x00\x01\x00\x00\x00\x01\x04\x00\xfe\x00\x00\x00\xff\x00\x00\x00\x00\x00\x00\x00\x01";

const TIFF_1X1: &[u8] = &[
    0x49, 0x49, 0x2a, 0x00, 0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x01, 0x03, 0x00, 0x01, 0x00,
    0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

// Muestras canónicas de audio y vídeo
const AUDIO_FLAC: &[u8] = include_bytes!("datos/tono.flac");
const AUDIO_MP3: &[u8] = include_bytes!("datos/tono.mp3");
const AUDIO_OGG: &[u8] = include_bytes!("datos/tono.ogg");
const AUDIO_ADTS: &[u8] = include_bytes!("datos/tono.adts");
const AUDIO_M4A: &[u8] = include_bytes!("datos/tono.m4a");
const AUDIO_WAV: &[u8] = b"RIFF$\x00\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00D\xac\x00\x00\x88X\x01\x00\x02\x00\x10\x00data\x00\x00\x00\x00";

const VIDEO_MP4: &[u8] = include_bytes!("datos/orden-h264.mp4");
const VIDEO_WEBM: &[u8] = include_bytes!("datos/video-vp9.webm");
const VIDEO_AV1: &[u8] = include_bytes!("datos/orden-av1.webm");

/// Genera un vector de bytes pseudoaleatorios con longitudes variadas (0 a max_len).
fn generar_datos_aleatorios(rng: &mut StdRng, max_len: usize) -> Vec<u8> {
    let len = rng.gen_range(0..=max_len);
    let mut buf = vec![0u8; len];
    rng.fill_bytes(&mut buf);
    buf
}

/// Muta un vector de bytes aplicando inserciones, volteo de bits, truncado y bytes nulos.
fn mutar_datos(rng: &mut StdRng, original: &[u8]) -> Vec<u8> {
    if original.is_empty() {
        return vec![rng.gen::<u8>()];
    }
    let mut mutado = original.to_vec();
    let num_mutaciones = rng.gen_range(1..=4);
    for _ in 0..num_mutaciones {
        if mutado.is_empty() {
            mutado.push(rng.gen::<u8>());
            continue;
        }
        match rng.gen_range(0..5) {
            0 => {
                let idx = rng.gen_range(0..mutado.len());
                let bit = 1 << rng.gen_range(0..8);
                mutado[idx] ^= bit;
            }
            1 => {
                let nuevo_tam = rng.gen_range(0..mutado.len());
                mutado.truncate(nuevo_tam);
            }
            2 => {
                let idx = rng.gen_range(0..=mutado.len());
                let bytes_raros = [0x00, 0xFF, 0x0A, 0x0D, 0x3C, 0x3E, 0x22, 0x27];
                mutado.insert(idx, bytes_raros[rng.gen_range(0..bytes_raros.len())]);
            }
            3 => {
                let byte = rng.gen::<u8>();
                mutado.extend(std::iter::repeat_n(byte, rng.gen_range(1..=16)));
            }
            _ => {
                let idx = rng.gen_range(0..mutado.len());
                mutado[idx] = 0;
            }
        }
    }
    mutado
}

/// Muta el cuerpo de un formato preservando los bytes mágicos iniciales.
fn mutar_preservando_cabecera(rng: &mut StdRng, muestra: &[u8], bytes_cabecera: usize) -> Vec<u8> {
    let corte = bytes_cabecera.min(muestra.len());
    let cabecera = &muestra[..corte];
    let resto = &muestra[corte..];
    let mut mutado = cabecera.to_vec();
    mutado.extend(mutar_datos(rng, resto));
    mutado
}

#[test]
fn fuzz_parser_html_nunca_entra_en_panico() {
    let mut rng = StdRng::seed_from_u64(SEMILLA_FUZZ);
    let limites = LimitesHtml::SIN_TOPES;
    let url_base = "http://ejemplofuzz12345.onion/indice.html";

    let plantillas_base: [&[u8]; 4] = [
        b"<html><body><h1>Hola</h1><p>Texto <a href='enlace'>link</a></p></body></html>",
        b"<script>alert('xss')</script><!-- comentario --><div style='color:red'>div</div>",
        b"<!DOCTYPE html><html><head><title>Titulo</title></head><body>&amp;&lt;&gt;</body></html>",
        "<p dir='rtl'>\u{202E}Texto bidi hostil\u{202C}</p><a href='http://secreto.onion'>ok</a>"
            .as_bytes(),
    ];

    for i in 0..ITERACIONES_FUZZING_HTML {
        let entrada = if i < plantillas_base.len() {
            plantillas_base[i].to_vec()
        } else if rng.gen_bool(0.3) {
            generar_datos_aleatorios(&mut rng, 2048)
        } else {
            let plantilla = plantillas_base[rng.gen_range(0..plantillas_base.len())];
            mutar_datos(&mut rng, plantilla)
        };

        let res = catch_unwind(|| {
            let _ = sanitizar_html(&entrada, url_base, limites);
        });
        assert!(
            res.is_ok(),
            "El parser HTML sufrió un pánico con la entrada de iteración {i} (len={})",
            entrada.len()
        );
    }
}

#[test]
fn fuzz_limpieza_de_texto_nunca_entra_en_panico() {
    let mut rng = StdRng::seed_from_u64(SEMILLA_FUZZ ^ 0x11223344);

    for i in 0..ITERACIONES_FUZZING_TEXTO {
        let bytes = generar_datos_aleatorios(&mut rng, 1024);
        let texto_crudo = String::from_utf8_lossy(&bytes);

        let res = catch_unwind(|| {
            let _ = limpiar_texto(&texto_crudo);
        });
        assert!(
            res.is_ok(),
            "La limpieza de texto sufrió un pánico en la iteración {i}"
        );
    }
}

#[test]
fn fuzz_decodificador_imagenes_nunca_entra_en_panico() {
    let mut rng = StdRng::seed_from_u64(SEMILLA_FUZZ ^ 0xAABBCCDD);
    let casos: [(FormatoImagen, &[u8], usize); 9] = [
        (FormatoImagen::Png, PNG_1X1, 8),
        (FormatoImagen::Gif, GIF_1X1, 6),
        (FormatoImagen::Jpeg, JPEG_1X1, 3),
        (FormatoImagen::Webp, WEBP_1X1, 12),
        (FormatoImagen::Avif, AVIF_SAMPLE, 12),
        (FormatoImagen::Bmp, BMP_1X1, 2),
        (FormatoImagen::Tiff, TIFF_1X1, 4),
        (FormatoImagen::Ico, ICO_1X1, 4),
        (FormatoImagen::Qoi, QOI_1X1, 4),
    ];

    let cfg_worker = ConfiguracionWorker::default();

    for i in 0..ITERACIONES_FUZZING_IMAGENES {
        let (formato, muestra, cabecera_len) = casos[i % casos.len()];
        let datos = if i % 4 == 0 {
            // Caso truncado con cabecera válida pero longitud < 16:
            // Asegura que pasa `comprobar_firma` y penetra a los decodificadores internos.
            muestra[..cabecera_len.max(10).min(muestra.len())].to_vec()
        } else if i % 4 == 1 {
            // Muestra válida completa
            muestra.to_vec()
        } else if i % 4 == 2 {
            // Muestra válida con cuerpo mutado conservando cabecera válida
            mutar_preservando_cabecera(&mut rng, muestra, cabecera_len)
        } else {
            // Ruido aleatorio puro
            generar_datos_aleatorios(&mut rng, 2048)
        };

        let res = catch_unwind(|| {
            let _ = decodificar_imagen(formato, &datos, &cfg_worker);
        });
        assert!(
            res.is_ok(),
            "La decodificación de imagen ({formato:?}) sufrió un pánico en iteración {i} (len={})",
            datos.len()
        );
    }
}

#[test]
fn fuzz_descompresor_nunca_entra_en_panico() {
    let mut rng = StdRng::seed_from_u64(SEMILLA_FUZZ ^ 0x99887766);
    let codificaciones = [
        Codificacion::Gzip,
        Codificacion::Deflate,
        Codificacion::Brotli,
        Codificacion::Zstd,
    ];
    let limite_bytes = 64 * 1024;

    // Flujos comprimidos canónicos válidos
    let muestra_gzip = [
        0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x03, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ];
    let muestra_deflate = [0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01];
    let muestra_zstd = [0x28, 0xb5, 0x2f, 0xfd, 0x00, 0x58, 0x01, 0x00, 0x00];
    let muestra_brotli = [0x06, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00];

    for i in 0..ITERACIONES_FUZZING_DESCOMPRESION {
        let cod = codificaciones[i % codificaciones.len()];
        let datos = match cod {
            Codificacion::Gzip => {
                // Al menos la mitad de las pruebas Gzip inician con [0x1f, 0x8b] válido para
                // penetrar la comprobación de cabecera y vigilar al descompresor real.
                if rng.gen_bool(0.6) {
                    mutar_preservando_cabecera(&mut rng, &muestra_gzip, 2)
                } else {
                    generar_datos_aleatorios(&mut rng, 1024)
                }
            }
            Codificacion::Deflate => {
                if rng.gen_bool(0.5) {
                    mutar_preservando_cabecera(&mut rng, &muestra_deflate, 2)
                } else {
                    generar_datos_aleatorios(&mut rng, 1024)
                }
            }
            Codificacion::Zstd => {
                if rng.gen_bool(0.5) {
                    mutar_preservando_cabecera(&mut rng, &muestra_zstd, 4)
                } else {
                    generar_datos_aleatorios(&mut rng, 1024)
                }
            }
            Codificacion::Brotli => {
                if rng.gen_bool(0.5) {
                    mutar_preservando_cabecera(&mut rng, &muestra_brotli, 2)
                } else {
                    generar_datos_aleatorios(&mut rng, 1024)
                }
            }
            Codificacion::Identidad => generar_datos_aleatorios(&mut rng, 1024),
        };

        let res = catch_unwind(move || {
            let _ = descomprimir(datos, cod, limite_bytes);
        });
        assert!(
            res.is_ok(),
            "El descompresor ({cod:?}) sufrió un pánico en iteración {i}"
        );
    }
}

#[test]
fn fuzz_fuente_audio_nunca_entra_en_panico() {
    let mut rng = StdRng::seed_from_u64(SEMILLA_FUZZ ^ 0x55667788);
    let casos: [(Contenedor, &[u8], usize); 6] = [
        (Contenedor::Flac, AUDIO_FLAC, 4),
        (Contenedor::Mp3, AUDIO_MP3, 3),
        (Contenedor::Ogg, AUDIO_OGG, 4),
        (Contenedor::Adts, AUDIO_ADTS, 2),
        (Contenedor::Mp4, AUDIO_M4A, 8),
        (Contenedor::Wav, AUDIO_WAV, 4),
    ];

    for i in 0..ITERACIONES_FUZZING_AUDIO {
        let (contenedor, muestra, cabecera_len) = casos[i % casos.len()];
        let datos = if rng.gen_bool(0.6) {
            mutar_preservando_cabecera(&mut rng, muestra, cabecera_len)
        } else {
            generar_datos_aleatorios(&mut rng, 4096)
        };

        let datos_arc: Arc<[u8]> = Arc::from(datos.as_slice());
        let res = catch_unwind(|| {
            if let Ok(Some(mut fuente)) = fuente_audio::abrir(contenedor, datos_arc) {
                let _ = fuente.siguiente();
            }
        });
        assert!(
            res.is_ok(),
            "La fuente de audio ({contenedor:?}) sufrió un pánico en iteración {i}"
        );
    }
}

#[test]
fn fuzz_fuente_video_nunca_entra_en_panico() {
    let mut rng = StdRng::seed_from_u64(SEMILLA_FUZZ ^ 0x66778899);
    let cfg_worker = ConfiguracionWorker::default();
    let casos: [(Contenedor, &[u8], usize); 3] = [
        (Contenedor::Mp4, VIDEO_MP4, 8),
        // Nota: video-vp9.webm se prueba como verificación de rechazo seguro (VP9 no está admitido en WoDW).
        (Contenedor::Matroska, VIDEO_WEBM, 4),
        (Contenedor::Matroska, VIDEO_AV1, 4),
    ];

    for i in 0..ITERACIONES_FUZZING_VIDEO {
        let (contenedor, muestra, cabecera_len) = casos[i % casos.len()];
        let datos = if rng.gen_bool(0.6) {
            mutar_preservando_cabecera(&mut rng, muestra, cabecera_len)
        } else {
            generar_datos_aleatorios(&mut rng, 4096)
        };

        let datos_arc: Arc<[u8]> = Arc::from(datos.as_slice());
        let res = catch_unwind(|| {
            if let Ok(Some(mut fuente)) = fuente_video::abrir(contenedor, datos_arc, &cfg_worker) {
                let _ = fuente.siguiente();
            }
        });
        assert!(
            res.is_ok(),
            "La fuente de vídeo ({contenedor:?}) sufrió un pánico en iteración {i}"
        );
    }
}

#[test]
fn fuzz_lector_http_y_chunked_nunca_entra_en_panico() {
    let mut rng = StdRng::seed_from_u64(SEMILLA_FUZZ ^ 0x778899AA);
    let rt = tokio::runtime::Runtime::new().expect("runtime tokio");
    let red = ConfiguracionRedHttp {
        tiempo_espera_lectura_ms: 100,
        limite_cabeceras_bytes: 4096,
        limite_cuerpo_bytes: 65536,
        limite_cuerpo_medios_bytes: 65536,
        jitter_min_ms: 0,
        jitter_max_ms: 0,
        ..Default::default()
    };

    let plantillas_http: [&[u8]; 3] = [
        b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 13\r\n\r\n<html></html>",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n",
        b"HTTP/1.1 301 Moved Permanently\r\nLocation: http://otro.onion/\r\n\r\n",
    ];

    for i in 0..ITERACIONES_FUZZING_HTTP {
        let datos_respuesta = if rng.gen_bool(0.6) {
            let p = plantillas_http[rng.gen_range(0..plantillas_http.len())];
            mutar_datos(&mut rng, p)
        } else {
            generar_datos_aleatorios(&mut rng, 1024)
        };

        let res = catch_unwind(|| {
            rt.block_on(async {
                let (mut cliente, mut servidor) = duplex(16 * 1024);
                let datos_envio = datos_respuesta.clone();
                tokio::spawn(async move {
                    let mut peticion = [0u8; 1024];
                    let _ = servidor.read(&mut peticion).await;
                    let _ = servidor.write_all(&datos_envio).await;
                });

                if let Ok(peticion) = PeticionHttp::get("fuzzing.onion", 80, "/") {
                    let _ = tokio::time::timeout(
                        Duration::from_millis(150),
                        ejecutar_peticion_en_flujo(&mut cliente, &peticion, &red),
                    )
                    .await;
                }
            });
        });
        assert!(
            res.is_ok(),
            "El lector HTTP sufrió un pánico en iteración {i}"
        );
    }
}

#[test]
fn fuzz_parser_configuracion_nunca_entra_en_panico() {
    let mut rng = StdRng::seed_from_u64(SEMILLA_FUZZ ^ 0x44556677);

    for i in 0..ITERACIONES_FUZZING_CONFIGURACION {
        let bytes = generar_datos_aleatorios(&mut rng, 512);
        let texto_toml = String::from_utf8_lossy(&bytes);

        let res = catch_unwind(|| {
            let _ = ConfiguracionWodw::desde_texto(&texto_toml);
        });
        assert!(
            res.is_ok(),
            "El parser de configuración sufrió un pánico en iteración {i}"
        );
    }
}

#[test]
fn fuzz_detector_direcciones_gemelas_nunca_entra_en_panico() {
    let mut rng = StdRng::seed_from_u64(SEMILLA_FUZZ ^ 0x33445566);
    let cfg = ConfiguracionSeguridad::default();

    let verificadas = vec![
        DireccionVerificada::desde_url(
            "http://duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion",
        )
        .expect("url valida"),
        DireccionVerificada::desde_url(
            "http://juhanurmihxlp77nkq76byazcldeqfhfdvfumho5cxj6pttuteghcid.onion",
        )
        .expect("url valida"),
    ];

    for i in 0..ITERACIONES_FUZZING_GEMELAS {
        let bytes = generar_datos_aleatorios(&mut rng, 128);
        let url_candidata = String::from_utf8_lossy(&bytes);

        let res = catch_unwind(|| {
            let _ = buscar_gemela(&url_candidata, &verificadas, &cfg);
        });
        assert!(
            res.is_ok(),
            "El detector de gemelas sufrió un pánico en iteración {i}"
        );
    }
}

#[test]
fn calibracion_arnes_fuzzing_detecta_panicos_reales() {
    // Calibración:
    // Un pánico intencionado dentro de un arnés DEBE hacer fallar la comprobación.
    let res = catch_unwind(|| {
        panic!("Pánico de calibración simulado");
    });
    assert!(
        res.is_err(),
        "El arnés debe detectar y atrapar pánicos reales"
    );
}
