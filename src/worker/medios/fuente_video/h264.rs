//! H.264 sobre el módulo único [`super::decodificacion_h264`] (`crust-h264-video-decoder` v0.3.0,
//! Rust sin `unsafe`): preparación a partir de la configuración `avcC` del MP4, paso de las
//! muestras a Annex B, comprobación de límites de resolución y reconstrucción de cada fotograma a
//! RGBA.

use super::decodificacion_h264::{dimensiones_sps, DecodificadorUnidadH264};
use super::{exigir_limite, RechazoVideo};
use crate::configuracion::ConfiguracionWorker;
use crate::ipc::mensajes::FotogramaVideo;
use crate::worker::yuv::{self, FotogramaYuv, Matriz, Plano, Submuestreo};
use crust_h264_video_decoder::{ChromaFormat, DecodedFrame};

/// Prefijo de inicio de unidad NAL en formato Annex B.
const INICIO_NAL: [u8; 4] = [0, 0, 0, 1];
/// Altura a partir de la cual se asume la matriz de color de alta definición.
const ALTO_ALTA_DEFINICION: usize = 720;
/// Profundidad de destino en bits por muestra para la reconstrucción RGBA.
const PROFUNDIDAD_RGBA_BITS: u8 = 8;
/// Posición en `avcC` de `AVCLevelIndication`, el `level_idc` del SPS (ISO/IEC 14496-15).
const AVCC_NIVEL: usize = 3;
/// Posición en `avcC` del byte con el tamaño del prefijo de longitud de NAL
/// (ISO/IEC 14496-15, `lengthSizeMinusOne`).
const AVCC_TAMANO_PREFIJO: usize = 4;
/// Bits de `lengthSizeMinusOne`.
const AVCC_MASCARA_TAMANO_PREFIJO: u8 = 0b11;
/// Posición en `avcC` del número de conjuntos SPS, al que siguen los PPS.
const AVCC_INICIO_CONJUNTOS: usize = 5;
/// Bits del número de SPS (los tres altos están reservados); el número de PPS ocupa el byte
/// entero.
const AVCC_MASCARAS_CUENTA: [u8; 2] = [0x1F, u8::MAX];
/// Bytes del tamaño que precede a cada conjunto de parámetros.
const AVCC_BYTES_LARGO_CONJUNTO: usize = 2;

/// Decodificador H.264 de una pista MP4: entrega las imágenes en orden de presentación.
///
/// Invariante: retiene como mucho las imágenes del DPB del nivel de la pista y ninguna por encima
/// del límite de resolución del Worker: el tamaño de cada SPS se comprueba antes de entregárselo
/// al decodificador, que reserva sus imágenes al leerlo.
pub(super) struct DecodificadorH264 {
    /// Adaptador único de `crust-h264-video-decoder` con reordenación por nivel.
    decodificador: DecodificadorUnidadH264,
    /// Bytes del prefijo de longitud de cada NAL en las muestras.
    longitud_nal: usize,
    /// Conjuntos de parámetros (SPS/PPS) en Annex B, para la primera muestra.
    cabecera: Option<Vec<u8>>,
}

impl DecodificadorH264 {
    /// Prepara el decodificador a partir de la configuración `avcC` del MP4.
    ///
    /// # Errors
    /// [`RechazoVideo::Invalido`] si la configuración está truncada o contiene un SPS inválido, y
    /// [`RechazoVideo::ExcedeLimites`] si uno de sus SPS supera el límite de resolución.
    pub(super) fn preparar(avcc: &[u8], cfg: &ConfiguracionWorker) -> Result<Self, RechazoVideo> {
        let invalido = |m: &str| RechazoVideo::Invalido(format!("configuración H.264: {m}"));
        let longitud_nal = usize::from(
            avcc.get(AVCC_TAMANO_PREFIJO)
                .ok_or_else(|| invalido("truncada"))?
                & AVCC_MASCARA_TAMANO_PREFIJO,
        ) + 1;
        let nivel = *avcc.get(AVCC_NIVEL).ok_or_else(|| invalido("truncada"))?;
        let cabecera = conjuntos_de_parametros(avcc).map_err(invalido)?;
        exigir_limite_de_los_sps(&cabecera, cfg)?;
        Ok(Self {
            decodificador: DecodificadorUnidadH264::nuevo(nivel),
            longitud_nal,
            cabecera: Some(cabecera),
        })
    }

    /// Decodifica una muestra (una unidad de acceso) y devuelve las imágenes que ya pueden salir,
    /// en orden de presentación. Una IDR vacía antes todo lo pendiente.
    ///
    /// # Errors
    /// Descripción si la muestra está dañada o ella o su imagen superan el límite de resolución.
    pub(super) fn decodificar(
        &mut self,
        muestra: &[u8],
        cfg: &ConfiguracionWorker,
    ) -> Result<Vec<DecodedFrame>, String> {
        let mut paquete = self.cabecera.take().unwrap_or_default();
        paquete.extend(a_annex_b(muestra, self.longitud_nal)?);
        exigir_limite_de_los_sps(&paquete, cfg).map_err(|rechazo| match rechazo {
            RechazoVideo::Invalido(m) | RechazoVideo::ExcedeLimites(m) => m,
        })?;
        let imagenes = self
            .decodificador
            .decodificar_unidad(&paquete)
            .map_err(|e| format!("flujo H.264 inválido: {e}"))?;
        for imagen in &imagenes {
            exigir_resolucion(imagen, cfg)?;
        }
        Ok(imagenes)
    }

    /// Termina el flujo y devuelve las imágenes pendientes en orden de presentación.
    ///
    /// # Errors
    /// Descripción si el flujo termina con una imagen incompleta o fuera del límite de resolución.
    pub(super) fn vaciar(
        &mut self,
        cfg: &ConfiguracionWorker,
    ) -> Result<Vec<DecodedFrame>, String> {
        let imagenes = self
            .decodificador
            .vaciar()
            .map_err(|e| format!("flujo H.264 inválido al cerrar la pista: {e}"))?;
        for imagen in &imagenes {
            exigir_resolucion(imagen, cfg)?;
        }
        Ok(imagenes)
    }
}

/// Rechaza, sin decodificar nada, una unidad de acceso con algún SPS inválido o cuyo tamaño
/// visible supere el límite del Worker: el contenedor puede declarar otro tamaño, pero el que
/// reserva el decodificador es el del SPS.
fn exigir_limite_de_los_sps(annex_b: &[u8], cfg: &ConfiguracionWorker) -> Result<(), RechazoVideo> {
    let a_u64 = |lado: usize| u64::try_from(lado).unwrap_or(u64::MAX);
    let dimensiones = dimensiones_sps(annex_b)
        .map_err(|e| RechazoVideo::Invalido(format!("SPS H.264 inválido: {e}")))?;
    for (ancho, alto) in dimensiones {
        exigir_limite(a_u64(ancho), a_u64(alto), cfg)?;
    }
    Ok(())
}

/// Rechaza una imagen por encima del límite de resolución del Worker.
fn exigir_resolucion(imagen: &DecodedFrame, cfg: &ConfiguracionWorker) -> Result<(), String> {
    let (a, h) = dimensiones(imagen)?;
    if cfg.admite_resolucion(a, h) {
        Ok(())
    } else {
        Err(format!("fotograma de {a}×{h} fuera del límite"))
    }
}

/// Ancho y alto de una imagen en el tipo del mensaje de vídeo.
fn dimensiones(imagen: &DecodedFrame) -> Result<(u32, u32), String> {
    Ok((
        u32::try_from(imagen.width()).map_err(|_| "ancho")?,
        u32::try_from(imagen.height()).map_err(|_| "alto")?,
    ))
}

/// SPS y PPS de `avcC`, cada uno con su prefijo de inicio Annex B.
fn conjuntos_de_parametros(avcc: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mut cabecera = Vec::new();
    let mut posicion = AVCC_INICIO_CONJUNTOS;
    for mascara in AVCC_MASCARAS_CUENTA {
        let cuenta = avcc.get(posicion).ok_or("truncada")? & mascara;
        posicion += 1;
        for _ in 0..cuenta {
            let largo = avcc
                .get(posicion..posicion + AVCC_BYTES_LARGO_CONJUNTO)
                .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
                .ok_or("truncada")?;
            let inicio = posicion + AVCC_BYTES_LARGO_CONJUNTO;
            let nal = avcc
                .get(inicio..inicio + largo)
                .ok_or("conjunto de parámetros truncado")?;
            cabecera.extend_from_slice(&INICIO_NAL);
            cabecera.extend_from_slice(nal);
            posicion = inicio + largo;
        }
    }
    Ok(cabecera)
}

/// Convierte una muestra con NAL prefijadas por su longitud a Annex B.
///
/// # Errors
/// Descripción si una longitud está truncada o una NAL se sale de la muestra.
fn a_annex_b(muestra: &[u8], longitud_nal: usize) -> Result<Vec<u8>, String> {
    let mut salida = Vec::with_capacity(muestra.len());
    let mut posicion = 0usize;
    while posicion < muestra.len() {
        let largo = muestra
            .get(posicion..posicion + longitud_nal)
            .ok_or("longitud de NAL truncada")?
            .iter()
            .fold(0usize, |acc, &b| (acc << u8::BITS) | usize::from(b));
        let inicio = posicion + longitud_nal;
        let nal = inicio
            .checked_add(largo)
            .and_then(|fin| muestra.get(inicio..fin))
            .ok_or("NAL que se sale de su muestra")?;
        salida.extend_from_slice(&INICIO_NAL);
        salida.extend_from_slice(nal);
        posicion = inicio + largo;
    }
    Ok(salida)
}

/// Traduce el formato de croma de `crust-h264-video-decoder` al submuestreo de [`yuv`].
fn submuestreo_de(formato: ChromaFormat) -> Submuestreo {
    match formato {
        ChromaFormat::Monochrome => Submuestreo::Monocromo,
        ChromaFormat::Yuv420 => Submuestreo::Medio,
        ChromaFormat::Yuv422 => Submuestreo::MedioHorizontal,
        ChromaFormat::Yuv444 => Submuestreo::Completo,
    }
}

/// Reduce un plano de 9 a 14 bits por muestra a 8 bits tomando los 8 bits más significativos.
fn escalar_a_8_bits(plano: &[u16], profundidad: u8) -> Vec<u8> {
    let desplazamiento = profundidad.saturating_sub(PROFUNDIDAD_RGBA_BITS);
    plano
        .iter()
        .map(|&muestra| u8::try_from(muestra >> desplazamiento).unwrap_or(u8::MAX))
        .collect()
}

/// Reconstruye a RGBA una imagen decodificada (8 bits directa o 9–14 bits escalada a 8 bits),
/// respetando su formato de croma (`Monochrome`, `Yuv420`, `Yuv422`, `Yuv444`) y usando
/// `chroma_width()` como paso de croma sin suponer 4:2:0.
///
/// # Errors
/// Descripción si la imagen supera el límite o sus planos no cuadran.
pub(super) fn a_rgba(
    imagen: &DecodedFrame,
    marca_ms: u64,
    cfg: &ConfiguracionWorker,
) -> Result<FotogramaVideo, String> {
    exigir_resolucion(imagen, cfg)?;
    let (a, h) = dimensiones(imagen)?;
    let rgba = match imagen {
        DecodedFrame::Bits8(f) => planos_a_rgba(
            f.width,
            f.height,
            f.chroma_format,
            f.chroma_width(),
            &f.y,
            &f.u,
            &f.v,
        )?,
        DecodedFrame::Bits16(f) => {
            let y = escalar_a_8_bits(&f.y, f.bit_depth_luma);
            let u = escalar_a_8_bits(&f.u, f.bit_depth_chroma);
            let v = escalar_a_8_bits(&f.v, f.bit_depth_chroma);
            planos_a_rgba(
                f.width,
                f.height,
                f.chroma_format,
                f.chroma_width(),
                &y,
                &u,
                &v,
            )?
        }
    };
    Ok(FotogramaVideo {
        marca_ms,
        ancho: a,
        alto: h,
        rgba,
    })
}

/// Convierte planos YUV de 8 bits sin relleno a RGBA opaco.
fn planos_a_rgba(
    ancho: usize,
    alto: usize,
    formato: ChromaFormat,
    paso_croma: usize,
    y: &[u8],
    u: &[u8],
    v: &[u8],
) -> Result<Vec<u8>, String> {
    let plano = |datos, paso| Plano { datos, paso };
    yuv::a_rgba(&FotogramaYuv {
        ancho,
        alto,
        y: plano(y, ancho),
        u: plano(u, paso_croma),
        v: plano(v, paso_croma),
        submuestreo: submuestreo_de(formato),
        matriz: if alto >= ALTO_ALTA_DEFINICION {
            Matriz::Bt709
        } else {
            Matriz::Bt601
        },
        rango_completo: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crust_h264_video_decoder::Frame;

    #[test]
    fn avcc_extrae_sps_y_pps_en_annex_b_y_rechaza_truncados() {
        // avcC mínimo: 1 SPS ([0x67, 0x42]) y 1 PPS ([0x68, 0xce, 0x06]).
        let avcc = [
            1, 0x42, 0x00, 0x1f, 0xff, // versión, perfil, compat, nivel, lengthSize=4
            0xe1, 0x00, 0x02, 0x67, 0x42, // 1 SPS de 2 bytes
            0x01, 0x00, 0x03, 0x68, 0xce, 0x06, // 1 PPS de 3 bytes
        ];
        let cabecera = conjuntos_de_parametros(&avcc).expect("avcC válido");
        assert_eq!(
            cabecera,
            vec![0, 0, 0, 1, 0x67, 0x42, 0, 0, 0, 1, 0x68, 0xce, 0x06]
        );
        assert!(conjuntos_de_parametros(&avcc[..avcc.len() - 1]).is_err());
    }

    #[test]
    fn a_annex_b_convierte_varias_nal_y_rechaza_desbordamientos() {
        let muestra = [0, 0, 0, 2, 0x65, 0x88, 0, 0, 0, 1, 0x09];
        assert_eq!(
            a_annex_b(&muestra, 4).expect("muestra válida"),
            vec![0, 0, 0, 1, 0x65, 0x88, 0, 0, 0, 1, 0x09]
        );
        // Longitud declarada mayor que la muestra.
        assert!(a_annex_b(&[0, 0, 0, 5, 0x65], 4).is_err());
        // Prefijo de longitud incompleto.
        assert!(a_annex_b(&[0, 0], 4).is_err());
    }

    #[test]
    fn a_rgba_soporta_todos_los_formatos_de_croma_y_profundidades_de_8_y_10_bits() {
        let cfg = ConfiguracionWorker::default();
        for (formato, croma_len) in [
            (ChromaFormat::Monochrome, 0),
            (ChromaFormat::Yuv420, 1),
            (ChromaFormat::Yuv422, 2),
            (ChromaFormat::Yuv444, 4),
        ] {
            let f8 = DecodedFrame::Bits8(Frame {
                width: 2,
                height: 2,
                chroma_format: formato,
                bit_depth_luma: 8,
                bit_depth_chroma: 8,
                y: vec![235; 4],
                u: vec![128; croma_len],
                v: vec![128; croma_len],
            });
            let out8 = a_rgba(&f8, 42, &cfg).expect("fotograma 8 bits válido");
            assert_eq!((out8.ancho, out8.alto, out8.marca_ms), (2, 2, 42));
            assert_eq!(&out8.rgba[..4], &[255, 255, 255, 255]);

            let f10 = DecodedFrame::Bits16(Frame {
                width: 2,
                height: 2,
                chroma_format: formato,
                bit_depth_luma: 10,
                bit_depth_chroma: 10,
                y: vec![235 << 2; 4],
                u: vec![128 << 2; croma_len],
                v: vec![128 << 2; croma_len],
            });
            let out10 = a_rgba(&f10, 84, &cfg).expect("fotograma 10 bits válido");
            assert_eq!((out10.ancho, out10.alto, out10.marca_ms), (2, 2, 84));
            assert_eq!(out10.rgba, out8.rgba);
        }
    }
}
