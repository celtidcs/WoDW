//! Barreras del vídeo: MP4 (H.264) y WebM (AV1) decodificados en el
//! Worker, fotogramas reconstruidos en orden de presentación, límite 4K
//! mirado en la cabecera, sonido por la cadena del audio y, sin pista de
//! audio, silencio que mantiene el reloj. Sin red ni procesos.

use wodw::configuracion::ConfiguracionWorker;
use wodw::ipc::mensajes::{
    FamiliaMedio, FotogramaVideo, OrdenWorker, RespuestaWorker, CANALES_SALIDA,
    FRECUENCIA_SALIDA_HZ,
};
use wodw::maestro::medios::validar_bloque;
use wodw::worker::EstadoWorker;

/// 64×48, 1 s a 10 fps, H.264 Baseline + AAC.
const MP4: &[u8] = include_bytes!("datos/video.mp4");
/// 64×48, 1 s a 10 fps, AV1 + Opus.
const WEBM: &[u8] = include_bytes!("datos/video.webm");
/// 32×32, 10 grises crecientes, H.264 High con fotogramas B, sin audio.
const ORDEN_H264: &[u8] = include_bytes!("datos/orden-h264.mp4");
/// 32×32, 10 grises crecientes, AV1, sin audio.
const ORDEN_AV1: &[u8] = include_bytes!("datos/orden-av1.webm");
/// VP9: fuera de la lista cerrada.
const VP9: &[u8] = include_bytes!("datos/video-vp9.webm");

/// Resultado de reproducir un vídeo entero.
struct Visto {
    dimensiones: Option<(u32, u32)>,
    audio: Vec<i16>,
    fotogramas: Vec<FotogramaVideo>,
}

fn ver(datos: &[u8], cfg: &ConfiguracionWorker) -> Result<Visto, RespuestaWorker> {
    let mut w = EstadoWorker::nuevo(cfg.clone());
    let apertura = w
        .atender(OrdenWorker::AbrirMedio {
            id_tarea: 1,
            familia: FamiliaMedio::Video,
            datos_crudos: datos.to_vec(),
        })
        .expect("respuesta");
    let RespuestaWorker::MedioAbierto { video, .. } = apertura else {
        return Err(apertura);
    };
    let mut visto = Visto {
        dimensiones: video,
        audio: Vec::new(),
        fotogramas: Vec::new(),
    };
    for _ in 0..1000 {
        let r = w
            .atender(OrdenWorker::SiguienteBloque { id_tarea: 1 })
            .expect("respuesta");
        if !matches!(r, RespuestaWorker::BloqueMedio { .. }) {
            return Err(r);
        }
        validar_bloque(&r, cfg).unwrap_or_else(|e| panic!("bloque rechazado por el Maestro: {e}"));
        let RespuestaWorker::BloqueMedio {
            audio_pcm,
            fotogramas,
            fin,
            ..
        } = r
        else {
            unreachable!()
        };
        visto.audio.extend(audio_pcm);
        visto.fotogramas.extend(fotogramas);
        if fin {
            return Ok(visto);
        }
    }
    panic!("el vídeo no termina");
}

fn segundos_de_audio(pcm: &[i16]) -> f64 {
    pcm.len() as f64 / f64::from(FRECUENCIA_SALIDA_HZ) / f64::from(CANALES_SALIDA)
}

/// MP4 y WebM salen con sus fotogramas y su sonido.
#[test]
fn mp4_y_webm_se_reproducen_con_imagen_y_sonido() {
    for (nombre, datos) in [("mp4", MP4), ("webm", WEBM)] {
        let v = ver(datos, &ConfiguracionWorker::default())
            .unwrap_or_else(|e| panic!("{nombre}: {e:?}"));
        assert_eq!(v.dimensiones, Some((64, 48)), "{nombre}");
        assert!(
            (9..=11).contains(&v.fotogramas.len()),
            "{nombre}: {} fotogramas",
            v.fotogramas.len()
        );
        for f in &v.fotogramas {
            assert_eq!(
                (f.ancho, f.alto, f.rgba.len()),
                (64, 48, 64 * 48 * 4),
                "{nombre}"
            );
            assert!(f.marca_ms < 1100, "{nombre}: marca {}", f.marca_ms);
        }
        let s = segundos_de_audio(&v.audio);
        assert!((0.9..1.15).contains(&s), "{nombre}: {s} s de audio");
        assert!(
            v.audio.iter().any(|&m| m.unsigned_abs() > 1000),
            "{nombre}: audio mudo"
        );
    }
}

/// Los fotogramas salen en orden de presentación (grises crecientes),
/// también con fotogramas B; sin audio, el bloque lleva silencio para el reloj.
#[test]
fn fotogramas_en_orden_de_presentacion_y_silencio_sin_audio() {
    for (nombre, datos) in [("h264", ORDEN_H264), ("av1", ORDEN_AV1)] {
        let v = ver(datos, &ConfiguracionWorker::default())
            .unwrap_or_else(|e| panic!("{nombre}: {e:?}"));
        assert_eq!(v.fotogramas.len(), 10, "{nombre}");
        let grises: Vec<u8> = v
            .fotogramas
            .iter()
            .map(|f| f.rgba[(16 * 32 + 16) * 4])
            .collect();
        assert!(
            grises.windows(2).all(|p| p[1] > p[0]),
            "{nombre}: grises {grises:?}"
        );
        let marcas: Vec<u64> = v.fotogramas.iter().map(|f| f.marca_ms).collect();
        assert!(
            marcas.windows(2).all(|p| p[1] > p[0]),
            "{nombre}: marcas {marcas:?}"
        );
        let s = segundos_de_audio(&v.audio);
        assert!((0.9..1.15).contains(&s), "{nombre}: {s} s de silencio");
        assert!(
            v.audio.iter().all(|&m| m == 0),
            "{nombre}: debe ser silencio"
        );
    }
}

/// Por encima del límite de resolución se rechaza antes de decodificar.
#[test]
fn video_por_encima_del_limite_es_alerta() {
    let cfg = ConfiguracionWorker {
        lado_largo_maximo_px: 63,
        lado_corto_maximo_px: 48,
        ..Default::default()
    };
    for (nombre, datos) in [("mp4", MP4), ("webm", WEBM)] {
        let r = ver(datos, &cfg);
        assert!(
            matches!(r, Err(RespuestaWorker::AlertaSeguridad { .. })),
            "{nombre}: {:?}",
            r.map(|v| v.fotogramas.len())
        );
    }
}

/// Un códec fuera de la lista se rechaza sin caída.
#[test]
fn codec_no_admitido_se_rechaza() {
    let r = ver(VP9, &ConfiguracionWorker::default());
    match r {
        Err(RespuestaWorker::ErrorTarea { mensaje, .. }) => {
            assert!(mensaje.contains("no admitido"), "{mensaje}")
        }
        otro => panic!(
            "se esperaba rechazo: {:?}",
            otro.map(|v| v.fotogramas.len())
        ),
    }
}

/// El Maestro rechaza fotogramas incoherentes.
#[test]
fn maestro_rechaza_fotogramas_incoherentes() {
    let cfg = ConfiguracionWorker::default();
    let f = |marca_ms, ancho: u32, alto: u32, bytes| FotogramaVideo {
        marca_ms,
        ancho,
        alto,
        rgba: vec![0; bytes],
    };
    let bloque = |fotogramas| RespuestaWorker::BloqueMedio {
        id_tarea: 1,
        audio_pcm: vec![],
        fotogramas,
        fin: false,
    };
    assert!(validar_bloque(&bloque(vec![f(0, 2, 2, 16), f(40, 2, 2, 16)]), &cfg).is_ok());
    assert!(
        validar_bloque(&bloque(vec![f(0, 2, 2, 15)]), &cfg).is_err(),
        "búfer que no cuadra"
    );
    assert!(
        validar_bloque(&bloque(vec![f(40, 2, 2, 16), f(0, 2, 2, 16)]), &cfg).is_err(),
        "marcas que retroceden"
    );
    assert!(
        validar_bloque(&bloque(vec![f(0, 3841, 1, 3841 * 4)]), &cfg).is_err(),
        "más de 4K"
    );
}

/// Ningún bloque supera el tope de bytes de una respuesta; los
/// fotogramas que no caben pasan al bloque siguiente sin perderse.
#[test]
fn bloques_respetan_el_tope_de_bytes() {
    let fotograma = 64 * 48 * 4;
    let cfg = ConfiguracionWorker {
        limite_mensaje_ipc_bytes: 1024 * 1024 + 2 * fotograma,
        ..Default::default()
    };
    let mut w = EstadoWorker::nuevo(cfg.clone());
    w.atender(OrdenWorker::AbrirMedio {
        id_tarea: 1,
        familia: FamiliaMedio::Video,
        datos_crudos: MP4.to_vec(),
    });
    let mut total = 0;
    for _ in 0..100 {
        let Some(RespuestaWorker::BloqueMedio {
            fotogramas, fin, ..
        }) = w.atender(OrdenWorker::SiguienteBloque { id_tarea: 1 })
        else {
            panic!("se esperaba un bloque");
        };
        assert!(
            fotogramas.len() <= 2,
            "{} fotogramas en un bloque",
            fotogramas.len()
        );
        total += fotogramas.len();
        if fin {
            break;
        }
    }
    assert!((9..=11).contains(&total), "{total} fotogramas en total");
}

/// Copia de un MP4 con el tamaño declarado en `tkhd` (16.16) y en la entrada `avc1` cambiado a
/// `lado`×`lado`; el SPS de `avcC`, que es el que decide el tamaño real, no se toca.
fn con_tamano_declarado(mp4: &[u8], lado: u16) -> Vec<u8> {
    let caja = |tipo: &[u8]| {
        mp4.windows(4)
            .position(|v| v == tipo)
            .unwrap_or_else(|| panic!("sin {tipo:?}"))
    };
    let tkhd = caja(b"tkhd") - 4;
    let fin_tkhd = tkhd
        + usize::try_from(u32::from_be_bytes(mp4[tkhd..tkhd + 4].try_into().unwrap())).unwrap();
    let avc1 = caja(b"avc1") - 4;
    let mut copia = mp4.to_vec();
    let fijo = (u32::from(lado) << 16).to_be_bytes();
    copia[fin_tkhd - 8..fin_tkhd - 4].copy_from_slice(&fijo);
    copia[fin_tkhd - 4..fin_tkhd].copy_from_slice(&fijo);
    copia[avc1 + 32..avc1 + 34].copy_from_slice(&lado.to_be_bytes());
    copia[avc1 + 34..avc1 + 36].copy_from_slice(&lado.to_be_bytes());
    copia
}

fn limite_cuadrado(lado: u32) -> ConfiguracionWorker {
    ConfiguracionWorker {
        lado_largo_maximo_px: lado,
        lado_corto_maximo_px: lado,
        ..Default::default()
    }
}

/// Manda el SPS, no lo que el contenedor declara. Un MP4 que se dice de 16×16 pero cuyo
/// SPS es de 32×32 se rechaza al abrirlo, antes de que el decodificador reserve sus imágenes.
#[test]
fn un_sps_por_encima_del_limite_se_rechaza_antes_de_decodificar() {
    let disfrazado = con_tamano_declarado(ORDEN_H264, 16);
    // Calibración: la copia reescrita sigue siendo un vídeo válido de 32×32.
    let visto = ver(&disfrazado, &limite_cuadrado(32)).expect("se reproduce");
    assert_eq!(
        visto.dimensiones,
        Some((16, 16)),
        "el contenedor declara 16×16"
    );
    assert_eq!(visto.fotogramas.len(), 10);
    assert!(visto
        .fotogramas
        .iter()
        .all(|f| (f.ancho, f.alto) == (32, 32)));

    let r = ver(&disfrazado, &limite_cuadrado(16));
    assert!(
        matches!(r, Err(RespuestaWorker::AlertaSeguridad { .. })),
        "{:?}",
        r.map(|v| v.fotogramas.len())
    );
}

/// Añade a `bits` los `n` bits bajos de `valor`, del más alto al más bajo.
fn poner_bits(bits: &mut Vec<bool>, valor: u32, n: u32) {
    bits.extend((0..n).rev().map(|i| (valor >> i) & 1 == 1));
}

/// Añade a `bits` `valor` en Exp-Golomb sin signo, `ue(v)` (UIT-T H.264, 9.1).
fn poner_ue(bits: &mut Vec<bool>, valor: u32) {
    let n = u32::BITS - (valor + 1).leading_zeros();
    poner_bits(bits, 0, n - 1);
    poner_bits(bits, valor + 1, n);
}

/// SPS H.264 Baseline mínimo (UIT-T H.264, 7.3.2.1.1) con identificador 1 y `mbs`×`mbs`
/// macrobloques, como unidad NAL (cabecera `0x67`).
fn sps_baseline(mbs: u32) -> Vec<u8> {
    let mut bits = Vec::new();
    for byte in [66, 0, 30] {
        poner_bits(&mut bits, byte, 8); // perfil, restricciones y nivel
    }
    for valor in [1, 0, 2, 1] {
        poner_ue(&mut bits, valor); // id 1, log2_max_frame_num − 4, POC de tipo 2, una referencia
    }
    poner_bits(&mut bits, 0, 1); // sin huecos en frame_num
    poner_ue(&mut bits, mbs - 1);
    poner_ue(&mut bits, mbs - 1);
    // Solo cuadros, 8x8 directo, sin recorte, sin VUI y bit de parada.
    bits.extend([true, true, false, false, true]);
    bits.resize(bits.len().div_ceil(8) * 8, false);
    let mut nal = vec![0x67];
    nal.extend(
        bits.chunks(8)
            .map(|b| b.iter().fold(0u8, |acc, &bit| acc << 1 | u8::from(bit))),
    );
    assert!(
        !nal.windows(3).any(|v| v[0] == 0 && v[1] == 0 && v[2] <= 3),
        "sin bytes de prevención"
    );
    nal
}

/// Copia de un MP4 con `nal` metida al principio de su primera muestra (prefijo de 4 bytes),
/// corrigiendo el tamaño de la muestra (`stsz`), los desplazamientos posteriores (`stco`) y `mdat`.
fn con_nal_en_la_primera_muestra(mp4: &[u8], nal: &[u8]) -> Vec<u8> {
    let posicion = |tipo: &[u8]| mp4.windows(4).position(|v| v == tipo).expect("caja") - 4;
    let leer = |i: usize| u32::from_be_bytes(mp4[i..i + 4].try_into().expect("4 bytes"));
    let avcc = posicion(b"avcC");
    assert_eq!(mp4[avcc + 12] & 0b11, 3, "prefijo de longitud de 4 bytes");
    let extra = u32::try_from(4 + nal.len()).expect("tamaño");
    let (stsz, stco, mdat) = (posicion(b"stsz"), posicion(b"stco"), posicion(b"mdat"));
    let inicio = leer(stco + 16);
    let mut copia = mp4.to_vec();
    let escribir = |copia: &mut Vec<u8>, i: usize, valor: u32| {
        copia[i..i + 4].copy_from_slice(&valor.to_be_bytes());
    };
    escribir(&mut copia, stsz + 20, leer(stsz + 20) + extra);
    for k in 0..leer(stco + 12) as usize {
        let i = stco + 16 + 4 * k;
        if leer(i) > inicio {
            escribir(&mut copia, i, leer(i) + extra);
        }
    }
    escribir(&mut copia, mdat, leer(mdat) + extra);
    assert!(
        mdat < stco,
        "mdat antes de moov: los desplazamientos de las cajas no cambian"
    );
    let mut insercion = (extra - 4).to_be_bytes().to_vec();
    insercion.extend_from_slice(nal);
    copia.splice(inicio as usize..inicio as usize, insercion);
    copia
}

/// Un SPS que llega dentro de una muestra (no en `avcC`) también se mira antes de
/// decodificar. Lleva el identificador 1, que el PPS no usa: sin la comprobación, el vídeo se
/// reproduciría como si nada.
#[test]
fn un_sps_dentro_de_una_muestra_se_comprueba_antes_de_decodificar() {
    let cfg = limite_cuadrado(32);
    // Calibración: con un SPS dentro del límite, la copia se reproduce entera.
    let visto = ver(
        &con_nal_en_la_primera_muestra(ORDEN_H264, &sps_baseline(2)),
        &cfg,
    )
    .expect("se reproduce");
    assert_eq!(visto.fotogramas.len(), 10);

    let r = ver(
        &con_nal_en_la_primera_muestra(ORDEN_H264, &sps_baseline(3)),
        &cfg,
    );
    match r {
        Err(RespuestaWorker::ErrorTarea { mensaje, .. }) => {
            assert!(mensaje.contains("48×48"), "{mensaje}")
        }
        otro => panic!(
            "se esperaba rechazo: {:?}",
            otro.map(|v| v.fotogramas.len())
        ),
    }
}
