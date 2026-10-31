//! El Worker real procesa todo su repertorio sin que el filtro seccomp lo mate.
//!
//! Pasa por el ejecutable `wodw-worker`, confinado como en producción, cada clase de contenido que
//! sabe procesar: una página HTML, imágenes de los nueve formatos admitidos (generadas aquí), los
//! audios y vídeos de `tests/datos`, y de cada muestra varias versiones dañadas de forma
//! determinista (para recorrer también los caminos de error de los decodificadores). Es el arnés
//! del inventario de llamadas al sistema (se ejecuta bajo `strace` en Linux) y, con la lista
//! blanca, la barrera de que no falta ninguna: un Worker muerto por el filtro es un fallo.

use std::path::{Path, PathBuf};
use wodw::configuracion::ConfiguracionWorker;
use wodw::error::ErrorApp;
use wodw::ipc::mensajes::{FamiliaMedio, FormatoImagen, OrdenWorker, RespuestaWorker};
use wodw::maestro::medios::productor::CanalMedio;
use wodw::maestro::ProcesadorSubworker;

/// Versiones dañadas de cada muestra, además de la original.
const MUTACIONES_POR_MUESTRA: u64 = 3;
/// Bytes cambiados en cada versión dañada.
const BYTES_CAMBIADOS: usize = 16;
/// Bytes iniciales que no se tocan, para que el decodificador reconozca el formato y entre.
const CABECERA_INTACTA: usize = 64;
/// Tope de bloques pedidos por medio (los de `tests/datos` duran segundos).
const MAX_BLOQUES: usize = 400;
/// Lado de las imágenes generadas.
const LADO_IMAGEN: u32 = 48;

fn procesador() -> ProcesadorSubworker {
    ProcesadorSubworker::nuevo(
        PathBuf::from(env!("CARGO_BIN_EXE_wodw-worker")),
        ConfiguracionWorker::default(),
    )
    .unwrap()
}

/// Generador determinista (xorshift64*) para dañar las muestras siempre igual.
fn mutar(datos: &[u8], semilla: u64) -> Vec<u8> {
    let mut salida = datos.to_vec();
    if salida.len() <= CABECERA_INTACTA {
        return salida;
    }
    let mut estado = semilla.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for _ in 0..BYTES_CAMBIADOS {
        estado ^= estado >> 12;
        estado ^= estado << 25;
        estado ^= estado >> 27;
        let valor = estado.wrapping_mul(0x2545_F491_4F6C_DD1D);
        let posicion = CABECERA_INTACTA + (valor as usize) % (salida.len() - CABECERA_INTACTA);
        salida[posicion] ^= (valor >> 56) as u8 | 1;
    }
    salida
}

/// Una imagen de prueba en cada formato que el `image` del crate sabe escribir.
fn imagenes() -> Vec<(FormatoImagen, Vec<u8>)> {
    use image::{ImageFormat, RgbaImage};
    let lienzo = RgbaImage::from_fn(LADO_IMAGEN, LADO_IMAGEN, |x, y| {
        image::Rgba([(x * 5) as u8, (y * 5) as u8, ((x + y) * 3) as u8, 255])
    });
    let rgb = image::DynamicImage::ImageRgba8(lienzo.clone()).to_rgb8();
    let mut muestras = Vec::new();
    for (formato, codificacion) in [
        (FormatoImagen::Png, ImageFormat::Png),
        (FormatoImagen::Gif, ImageFormat::Gif),
        (FormatoImagen::Webp, ImageFormat::WebP),
        (FormatoImagen::Bmp, ImageFormat::Bmp),
        (FormatoImagen::Tiff, ImageFormat::Tiff),
        (FormatoImagen::Ico, ImageFormat::Ico),
        (FormatoImagen::Qoi, ImageFormat::Qoi),
    ] {
        let mut bytes = std::io::Cursor::new(Vec::new());
        lienzo.write_to(&mut bytes, codificacion).unwrap();
        muestras.push((formato, bytes.into_inner()));
    }
    let mut jpeg = std::io::Cursor::new(Vec::new());
    rgb.write_to(&mut jpeg, ImageFormat::Jpeg).unwrap();
    muestras.push((FormatoImagen::Jpeg, jpeg.into_inner()));
    muestras.push((FormatoImagen::Avif, leer("imagen.avif")));
    muestras
}

fn leer(nombre: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/datos")
            .join(nombre),
    )
    .unwrap()
}

/// Audios y vídeos de `tests/datos`, con su familia.
fn medios() -> Vec<(String, FamiliaMedio, Vec<u8>)> {
    let mut muestras = Vec::new();
    let carpeta = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos");
    let mut entradas: Vec<_> = std::fs::read_dir(carpeta).unwrap().flatten().collect();
    entradas.sort_by_key(|e| e.file_name());
    for entrada in entradas {
        let nombre = entrada.file_name().to_string_lossy().into_owned();
        let familia = match nombre.rsplit('.').next() {
            Some("flac" | "m4a" | "mp3" | "ogg" | "opus") => FamiliaMedio::Audio,
            Some("mp4" | "webm") => FamiliaMedio::Video,
            _ => continue,
        };
        muestras.push((nombre, familia, std::fs::read(entrada.path()).unwrap()));
    }
    muestras
}

const PAGINA: &str = "<!DOCTYPE html><html><head><title>Repertorio &amp; prueba</title>\
<style>p{color:red}</style><script>alert(1)</script></head><body>\
<h1>Título con acentos: áéíóú ñ &#x1F600; &lt;b&gt;</h1>\
<p>Texto con <a href=\"http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuv.onion/x\">enlace</a> \
y <a href=\"/relativo?q=1#a\">otro</a>.</p><img src=\"/i.png\" alt=\"imagen\">\
<video src=\"v.mp4\"></video><audio src=\"a.ogg\"></audio><table><tr><td>celda</td></tr></table>\
<iframe src=\"http://x.onion/\"></iframe>\u{202E}texto invertido\u{202C}</body></html>";

/// Falla si el error es la muerte del Worker por el filtro seccomp.
fn exigir_sin_violacion(caso: &str, resultado: &Result<RespuestaWorker, ErrorApp>) {
    if let Err(ErrorApp::WorkerTerminado {
        violacion_llamada_sistema: true,
        detalle,
    }) = resultado
    {
        panic!("{caso}: el filtro seccomp mató al Worker ({detalle})");
    }
}

async fn reproducir(p: &ProcesadorSubworker, caso: &str, familia: FamiliaMedio, datos: Vec<u8>) {
    let mut canal = p.canal_medio().unwrap();
    let abrir = OrdenWorker::AbrirMedio {
        id_tarea: 1,
        familia,
        datos_crudos: datos,
    };
    let respuesta = canal.pedir(&abrir).await;
    exigir_sin_violacion(caso, &respuesta);
    if !matches!(respuesta, Ok(RespuestaWorker::MedioAbierto { .. })) {
        return;
    }
    for _ in 0..MAX_BLOQUES {
        let bloque = canal
            .pedir(&OrdenWorker::SiguienteBloque { id_tarea: 1 })
            .await;
        exigir_sin_violacion(caso, &bloque);
        match bloque {
            Ok(RespuestaWorker::BloqueMedio { fin: false, .. }) => {}
            _ => return,
        }
    }
}

#[tokio::test]
async fn el_worker_real_procesa_todo_su_repertorio_sin_que_el_filtro_lo_mate() {
    let p = procesador();
    for semilla in 0..=MUTACIONES_POR_MUESTRA {
        let html = if semilla == 0 {
            PAGINA.as_bytes().to_vec()
        } else {
            mutar(PAGINA.as_bytes(), semilla)
        };
        let orden = OrdenWorker::ProcesarHtml {
            id_tarea: 1,
            url_origen: "http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuv.onion/"
                .to_string(),
            contenido_html: html,
        };
        exigir_sin_violacion(&format!("html/{semilla}"), &p.procesar(&orden).await);
    }
    for (formato, original) in imagenes() {
        for semilla in 0..=MUTACIONES_POR_MUESTRA {
            let datos = if semilla == 0 {
                original.clone()
            } else {
                mutar(&original, semilla)
            };
            let orden = OrdenWorker::ProcesarImagen {
                id_tarea: 1,
                formato,
                datos_crudos: datos,
            };
            exigir_sin_violacion(&format!("{formato:?}/{semilla}"), &p.procesar(&orden).await);
        }
    }
    for (nombre, familia, original) in medios() {
        for semilla in 0..=MUTACIONES_POR_MUESTRA {
            let datos = if semilla == 0 {
                original.clone()
            } else {
                mutar(&original, semilla)
            };
            reproducir(&p, &format!("{nombre}/{semilla}"), familia, datos).await;
        }
    }
}
