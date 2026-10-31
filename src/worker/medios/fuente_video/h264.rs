//! H.264 con nuestra copia corregida de `rusty_h264` (Rust sin `unsafe`, en `parches/`):
//! preparación del decodificador a partir de la configuración `avcC` del MP4, paso de las
//! muestras a Annex B, reordenación a orden de presentación y reconstrucción de cada fotograma a
//! RGBA.

use super::reordenacion_h264::OrdenPresentacionH264;
use super::{exigir_limite, RechazoVideo};
use crate::configuracion::ConfiguracionWorker;
use crate::ipc::mensajes::FotogramaVideo;
use crate::worker::yuv::{self, FotogramaYuv, Matriz, Plano, Submuestreo};
use rusty_h264_common::nal::{emulation_unprevent, split_annex_b};
use rusty_h264_common::{NalUnitType, YuvFrame};
use rusty_h264_decoder::Sps;

/// Prefijo de inicio de unidad NAL en formato Annex B.
const INICIO_NAL: [u8; 4] = [0, 0, 0, 1];
/// Altura a partir de la cual se asume la matriz de color de alta definición.
const ALTO_ALTA_DEFINICION: usize = 720;
/// Posición en `avcC` de `AVCLevelIndication`, el `level_idc` del SPS (ISO/IEC 14496-15).
const AVCC_NIVEL: usize = 3;
/// Posición en `avcC` del byte con el tamaño del prefijo de longitud de NAL
/// (ISO/IEC 14496-15, `lengthSizeMinusOne`).
const AVCC_TAMANO_PREFIJO: usize = 4;
/// Bits de `lengthSizeMinusOne`.
const AVCC_MASCARA_TAMANO_PREFIJO: u8 = 0b11;
/// Posición en `avcC` del número de conjuntos SPS, al que siguen los PPS.
const AVCC_INICIO_CONJUNTOS: usize = 5;
/// Bits del número de SPS (los tres altos están reservados); el número de PPS
/// ocupa el byte entero.
const AVCC_MASCARAS_CUENTA: [u8; 2] = [0x1F, u8::MAX];
/// Bytes del tamaño que precede a cada conjunto de parámetros.
const AVCC_BYTES_LARGO_CONJUNTO: usize = 2;

/// Decodificador H.264 de una pista: entrega las imágenes en orden de presentación.
///
/// Invariante: retiene como mucho las imágenes del DPB del nivel de la pista (véase
/// [`OrdenPresentacionH264`]) y ninguna por encima del límite de resolución del Worker: el
/// tamaño de cada SPS se comprueba antes de entregárselo al decodificador, que reserva sus
/// imágenes al leerlo.
pub(super) struct DecodificadorH264 {
    /// Decodificador (en caja: su estado es grande y la pista se mueve entre hilos).
    decodificador: Box<rusty_h264_decoder::Decoder>,
    /// Bytes del prefijo de longitud de cada NAL en las muestras.
    longitud_nal: usize,
    /// Conjuntos de parámetros (SPS/PPS) en Annex B, para la primera muestra.
    cabecera: Option<Vec<u8>>,
    /// Imágenes pendientes de salir, con la capacidad del nivel declarado en `avcC`.
    orden: OrdenPresentacionH264<YuvFrame>,
}

impl DecodificadorH264 {
    /// Prepara el decodificador a partir de la configuración `avcC` del MP4.
    ///
    /// # Errors
    /// [`RechazoVideo::Invalido`] si la configuración está truncada y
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
            decodificador: Box::default(),
            longitud_nal,
            cabecera: Some(cabecera),
            orden: OrdenPresentacionH264::new(nivel),
        })
    }

    /// Decodifica una muestra (una unidad de acceso) y devuelve las imágenes que ya pueden
    /// salir, en orden de presentación. Una IDR vacía antes todo lo pendiente.
    ///
    /// # Errors
    /// Descripción si la muestra está dañada o ella o su imagen superan el límite de resolución.
    pub(super) fn decodificar(
        &mut self,
        muestra: &[u8],
        cfg: &ConfiguracionWorker,
    ) -> Result<Vec<YuvFrame>, String> {
        let mut paquete = self.cabecera.take().unwrap_or_default();
        paquete.extend(a_annex_b(muestra, self.longitud_nal)?);
        exigir_limite_de_los_sps(&paquete, cfg).map_err(|rechazo| match rechazo {
            RechazoVideo::Invalido(m) | RechazoVideo::ExcedeLimites(m) => m,
        })?;
        let mut salida = self
            .orden
            .empezar_unidad(rusty_h264_decoder::au_is_idr(&paquete));
        let Some(imagen) = self
            .decodificador
            .decode(&paquete)
            .map_err(|e| format!("flujo H.264 inválido: {e}"))?
        else {
            return Ok(salida);
        };
        exigir_resolucion(&imagen, cfg)?;
        let dims = (imagen.width, imagen.height);
        salida.extend(self.orden.entrar(
            imagen,
            dims,
            self.decodificador.last_poc(),
            self.decodificador.last_has_mmco5(),
        ));
        Ok(salida)
    }

    /// Las imágenes pendientes, en orden de presentación (fin de pista o nueva IDR).
    pub(super) fn vaciar(&mut self) -> Vec<YuvFrame> {
        self.orden.vaciar()
    }
}

/// Rechaza, sin decodificar nada, una unidad de acceso con algún SPS cuyo tamaño visible supere
/// el límite del Worker: el contenedor puede declarar otro tamaño, pero el que reserva el
/// decodificador es el del SPS. Un SPS ilegible se deja pasar: el decodificador lo rechazará.
fn exigir_limite_de_los_sps(annex_b: &[u8], cfg: &ConfiguracionWorker) -> Result<(), RechazoVideo> {
    let a_u64 = |lado: usize| u64::try_from(lado).unwrap_or(u64::MAX);
    split_annex_b(annex_b)
        .into_iter()
        .filter(|nal| {
            nal.first()
                .is_some_and(|&cabecera| NalUnitType::from_id(cabecera) == NalUnitType::Sps)
        })
        .filter_map(|nal| Sps::parse(&emulation_unprevent(&nal[1..])).ok())
        .try_for_each(|sps| {
            exigir_limite(a_u64(sps.display_width()), a_u64(sps.display_height()), cfg).map(drop)
        })
}

/// Rechaza una imagen por encima del límite de resolución del Worker.
fn exigir_resolucion(imagen: &YuvFrame, cfg: &ConfiguracionWorker) -> Result<(), String> {
    let (a, h) = dimensiones(imagen)?;
    if cfg.admite_resolucion(a, h) {
        Ok(())
    } else {
        Err(format!("fotograma de {a}×{h} fuera del límite"))
    }
}

/// Ancho y alto de una imagen en el tipo del mensaje de vídeo.
fn dimensiones(imagen: &YuvFrame) -> Result<(u32, u32), String> {
    Ok((
        u32::try_from(imagen.width).map_err(|_| "ancho")?,
        u32::try_from(imagen.height).map_err(|_| "alto")?,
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

/// Reconstruye a RGBA una imagen decodificada. Los planos no llevan relleno: el paso de luma es
/// el ancho y el de croma (4:2:0, ancho siempre par tras el recorte), su mitad.
///
/// # Errors
/// Descripción si la imagen supera el límite o sus planos no cuadran.
pub(super) fn a_rgba(
    imagen: &YuvFrame,
    marca_ms: u64,
    cfg: &ConfiguracionWorker,
) -> Result<FotogramaVideo, String> {
    exigir_resolucion(imagen, cfg)?;
    let (a, h) = dimensiones(imagen)?;
    let (ancho, alto) = (imagen.width, imagen.height);
    let plano = |datos, paso| Plano { datos, paso };
    let paso_croma = ancho / 2;
    let rgba = yuv::a_rgba(&FotogramaYuv {
        ancho,
        alto,
        y: plano(&imagen.y, ancho),
        u: plano(&imagen.u, paso_croma),
        v: plano(&imagen.v, paso_croma),
        submuestreo: Submuestreo::Medio,
        matriz: if alto >= ALTO_ALTA_DEFINICION {
            Matriz::Bt709
        } else {
            Matriz::Bt601
        },
        rango_completo: false,
    })?;
    Ok(FotogramaVideo {
        marca_ms,
        ancho: a,
        alto: h,
        rgba,
    })
}
