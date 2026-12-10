//! Módulo adaptador único de `crust-h264-video-decoder` v0.3.0 para WoDW.
//!
//! Sigue la norma de integración de `crust-h264-video-decoder` (N3–N7, N10):
//! - Es el único módulo de WoDW que llama a `Decoder`, `split_access_units`, `au_is_idr`,
//!   `OrdenPresentacionH264`, `Sps` y las primitivas de análisis NAL de `crust-h264-common`.
//! - Fuera de este módulo solo se ven los resultados (`DecodedFrame`, `Frame`, `ChromaFormat`) y
//!   los errores (`DecodeError`).
//! - Cumple el recorrido N5 completo: vaciado previo a IDR, bucle `otra_salida()`, y al terminar
//!   `terminar_flujo()?`, vaciado del decodificador y vaciado del orden de presentación.

use crust_h264_common::nal::{emulation_unprevent, split_annex_b};
use crust_h264_common::NalUnitType;
use crust_h264_video_decoder::{
    au_is_idr, split_access_units, DecodeError, DecodedFrame, Decoder, OrdenPresentacionH264, Sps,
};

/// `level_idc` que se usa cuando el programa no conoce el nivel del flujo: el 5.1, que admite el
/// búfer de imágenes más grande a cualquier tamaño (UIT-T H.264, tabla A-1). Con un nivel menor
/// que el del flujo, las imágenes salen antes de tiempo y pueden salir desordenadas.
pub const NIVEL_POR_DEFECTO: u8 = 51;

/// Decodificador incremental de un flujo H.264 Annex B unidad de acceso a unidad de acceso, con
/// reordenación a orden de presentación acotada por el nivel del flujo.
pub struct DecodificadorUnidadH264 {
    /// Decodificador (en caja: su estado es grande y la pista se mueve entre hilos).
    decodificador: Box<Decoder>,
    /// Búfer de orden de presentación con capacidad para el `level_idc` del flujo.
    orden: OrdenPresentacionH264<DecodedFrame>,
}

impl DecodificadorUnidadH264 {
    /// Crea un decodificador nuevo para un flujo con nivel `nivel` (`level_idc`).
    #[must_use]
    pub fn nuevo(nivel: u8) -> Self {
        Self {
            decodificador: Box::new(Decoder::new()),
            orden: OrdenPresentacionH264::new(nivel),
        }
    }

    /// Decodifica una unidad de acceso Annex B y entrega a `presentar` las imágenes listas en
    /// orden de presentación, siguiendo el recorrido N5 completo.
    ///
    /// # Errors
    /// [`DecodeError`] si la unidad de acceso no se puede decodificar.
    pub fn decodificar_unidad_con<F>(
        &mut self,
        unidad: &[u8],
        mut presentar: F,
    ) -> Result<(), DecodeError>
    where
        F: FnMut(DecodedFrame),
    {
        let es_idr = au_is_idr(unidad);
        if es_idr {
            sacar_pendientes(&mut self.decodificador, &mut self.orden, &mut presentar);
        }
        self.orden
            .empezar_unidad(es_idr)
            .into_iter()
            .for_each(&mut presentar);
        let mut siguiente = self.decodificador.decode(unidad)?;
        while let Some(imagen) = siguiente {
            entrar(&self.decodificador, &mut self.orden, imagen, &mut presentar);
            siguiente = self.decodificador.otra_salida();
        }
        Ok(())
    }

    /// Decodifica una unidad de acceso Annex B y devuelve las imágenes listas en orden de
    /// presentación.
    ///
    /// # Errors
    /// [`DecodeError`] si la unidad de acceso no se puede decodificar.
    pub fn decodificar_unidad(&mut self, unidad: &[u8]) -> Result<Vec<DecodedFrame>, DecodeError> {
        let mut salida = Vec::new();
        self.decodificar_unidad_con(unidad, |imagen| salida.push(imagen))?;
        Ok(salida)
    }

    /// Cierra el flujo (`terminar_flujo`), extrae las imágenes aún retenidas por el decodificador y
    /// vacía el orden de presentación entregándolas a `presentar`.
    ///
    /// # Errors
    /// [`DecodeError`] si la última imagen quedó incompleta o hubo un error diferido.
    pub fn vaciar_con<F>(&mut self, mut presentar: F) -> Result<(), DecodeError>
    where
        F: FnMut(DecodedFrame),
    {
        self.decodificador.terminar_flujo()?;
        sacar_pendientes(&mut self.decodificador, &mut self.orden, &mut presentar);
        self.orden.vaciar().into_iter().for_each(presentar);
        Ok(())
    }

    /// Cierra el flujo y devuelve todas las imágenes pendientes en orden de presentación.
    ///
    /// # Errors
    /// [`DecodeError`] si `terminar_flujo` detecta un error (por ejemplo, imagen truncada).
    pub fn vaciar(&mut self) -> Result<Vec<DecodedFrame>, DecodeError> {
        let mut salida = Vec::new();
        self.vaciar_con(|imagen| salida.push(imagen))?;
        Ok(salida)
    }
}

/// Decodifica un flujo Annex B entero, que ya está en memoria, y devuelve sus fotogramas en orden
/// de presentación.
///
/// # Errors
/// El [`DecodeError`] de la primera unidad de acceso que no se puede decodificar, o
/// [`DecodeError::Truncated`] si la última imagen se queda sin todos sus macrobloques.
pub fn decodificar_flujo(flujo: &[u8]) -> Result<Vec<DecodedFrame>, DecodeError> {
    Decoder::new().decode_stream(flujo)
}

/// Decodifica un flujo Annex B unidad de acceso a unidad de acceso y entrega cada fotograma a
/// `presentar` en orden de presentación. Como mucho retiene las imágenes que caben en el búfer del
/// nivel `nivel` (`level_idc`).
///
/// # Errors
/// El [`DecodeError`] de la primera unidad que falla o el de `terminar_flujo`. Los fotogramas
/// entregados antes del error ya han llegado a `presentar`.
pub fn decodificar_por_unidades<F>(
    flujo: &[u8],
    nivel: u8,
    mut presentar: F,
) -> Result<(), DecodeError>
where
    F: FnMut(DecodedFrame),
{
    let mut decodificador = DecodificadorUnidadH264::nuevo(nivel);
    for unidad in split_access_units(flujo) {
        decodificador.decodificar_unidad_con(unidad, &mut presentar)?;
    }
    decodificador.vaciar_con(presentar)
}

/// Inspecciona los conjuntos SPS de un bloque Annex B sin decodificar ninguna imagen y devuelve
/// sus dimensiones visibles `(ancho, alto)`.
///
/// Se usa antes de entregar datos al decodificador para rechazar resoluciones por encima del
/// límite del Worker.
///
/// # Errors
/// [`DecodeError`] si un SPS presente en el bloque está dañado o usa un perfil no soportado.
pub fn dimensiones_sps(annex_b: &[u8]) -> Result<Vec<(usize, usize)>, DecodeError> {
    let mut dimensiones = Vec::new();
    for nal in split_annex_b(annex_b) {
        if nal
            .first()
            .is_some_and(|&cabecera| NalUnitType::from_id(cabecera) == NalUnitType::Sps)
        {
            let sps = Sps::parse(&emulation_unprevent(&nal[1..]))?;
            dimensiones.push((sps.display_width(), sps.display_height()));
        }
    }
    Ok(dimensiones)
}

/// Saca las imágenes que el decodificador aún retenía (un campo sin pareja, una imagen partida) y
/// las pasa por el orden de presentación.
fn sacar_pendientes<F: FnMut(DecodedFrame)>(
    decodificador: &mut Decoder,
    orden: &mut OrdenPresentacionH264<DecodedFrame>,
    presentar: &mut F,
) {
    while let Some(imagen) = decodificador.vaciar() {
        entrar(decodificador, orden, imagen, presentar);
    }
}

/// Mete una imagen recién decodificada en el orden de presentación, con el POC y la MMCO 5 que el
/// decodificador da para ella, y presenta las que ya pueden salir.
fn entrar<F: FnMut(DecodedFrame)>(
    decodificador: &Decoder,
    orden: &mut OrdenPresentacionH264<DecodedFrame>,
    imagen: DecodedFrame,
    presentar: &mut F,
) {
    let tamano = (imagen.width(), imagen.height());
    let listas = orden.entrar(
        imagen,
        tamano,
        decodificador.last_poc(),
        decodificador.last_has_mmco5(),
    );
    listas.into_iter().for_each(presentar);
}

/// Pruebas mínimas obligatorias N10 de la norma de integración de `crust-h264-video-decoder`, más
/// comprobación de inspección previa de SPS.
#[cfg(test)]
mod pruebas {
    use super::{decodificar_flujo, decodificar_por_unidades, dimensiones_sps, NIVEL_POR_DEFECTO};
    use crust_h264_video_decoder::{ChromaFormat, DecodedFrame};

    /// Flujos de prueba de la biblioteca con imágenes intra, P y B, en CAVLC y en CABAC, y con
    /// varios cortes por imagen y listas reordenadas.
    const FLUJOS: [&[u8]; 6] = [
        include_bytes!(
            "../../../../bibliotecas/crust-h264-video-decoder/tests/datos/fuzz_seeds/intra_48x32_qp26.264"
        ),
        include_bytes!(
            "../../../../bibliotecas/crust-h264-video-decoder/tests/datos/fuzz_seeds/inter_48x48_qp26.264"
        ),
        include_bytes!(
            "../../../../bibliotecas/crust-h264-video-decoder/tests/datos/fuzz_seeds/cabac_p.264"
        ),
        include_bytes!(
            "../../../../bibliotecas/crust-h264-video-decoder/tests/datos/fuzz_seeds/cabac_b.264"
        ),
        include_bytes!(
            "../../../../bibliotecas/crust-h264-video-decoder/tests/datos/cortes_data/mslice_reorden.264"
        ),
        include_bytes!(
            "../../../../bibliotecas/crust-h264-video-decoder/tests/datos/cortes_data/mslice_reorden_cabac.264"
        ),
    ];

    /// Menor `level_idc` de la norma (el nivel 1b): el búfer de presentación más pequeño.
    const NIVEL_MINIMO: u8 = 9;

    /// Una NAL de corte IDR sin SPS ni PPS delante: ningún decodificador puede interpretarla.
    const CORTE_SIN_PARAMETROS: [u8; 8] = [0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00];

    /// Los fotogramas de `flujo` decodificados unidad a unidad, con el nivel `nivel`.
    fn por_unidades(flujo: &[u8], nivel: u8) -> Vec<DecodedFrame> {
        let mut fotogramas = Vec::new();
        let resultado = decodificar_por_unidades(flujo, nivel, |f| fotogramas.push(f));
        assert_eq!(resultado, Ok(()), "el flujo de prueba se decodifica");
        fotogramas
    }

    /// N10.1: un flujo completo da todos sus fotogramas, con su tamaño, su formato y su
    /// profundidad.
    #[test]
    fn n10_1_un_flujo_completo_da_sus_fotogramas() {
        let fotogramas = decodificar_flujo(FLUJOS[0]).expect("el flujo de prueba se decodifica");
        assert!(!fotogramas.is_empty());
        for fotograma in &fotogramas {
            assert_eq!((fotograma.width(), fotograma.height()), (48, 32));
            assert_eq!(fotograma.chroma_format(), ChromaFormat::Yuv420);
            assert_eq!(fotograma.bit_depths(), (8, 8));
        }
    }

    /// N10.2: decodificar unidad a unidad da los mismos fotogramas, en el mismo orden, que
    /// decodificar el flujo entero.
    #[test]
    fn n10_2_por_unidades_da_lo_mismo_que_el_flujo_entero() {
        for (indice, flujo) in FLUJOS.iter().enumerate() {
            let entero = decodificar_flujo(flujo).expect("el flujo de prueba se decodifica");
            let por_partes = por_unidades(flujo, NIVEL_POR_DEFECTO);
            assert_eq!(por_partes, entero, "flujo {indice}");
        }
    }

    /// N10.3: un flujo que no se puede decodificar da un error, nunca un pánico ni un resultado
    /// vacío que lo oculte.
    #[test]
    fn n10_3_un_flujo_invalido_da_error_sin_panico() {
        assert!(decodificar_flujo(&CORTE_SIN_PARAMETROS).is_err());
        let mut presentados = 0;
        let resultado = decodificar_por_unidades(&CORTE_SIN_PARAMETROS, NIVEL_POR_DEFECTO, |_| {
            presentados += 1;
        });
        assert!(resultado.is_err());
        assert_eq!(presentados, 0);
    }

    /// N10.4: un flujo vacío no da fotogramas ni errores.
    #[test]
    fn n10_4_un_flujo_vacio_no_da_fotogramas() {
        assert_eq!(decodificar_flujo(&[]), Ok(Vec::new()));
        assert!(por_unidades(&[], NIVEL_POR_DEFECTO).is_empty());
    }

    /// N10.5: con el búfer de presentación más pequeño no se pierde ninguna imagen: solo salen
    /// antes.
    #[test]
    fn n10_5_un_nivel_pequeno_no_pierde_imagenes() {
        for (indice, flujo) in FLUJOS.iter().enumerate() {
            let entero = decodificar_flujo(flujo).expect("el flujo de prueba se decodifica");
            let pequeno = por_unidades(flujo, NIVEL_MINIMO);
            assert_eq!(pequeno.len(), entero.len(), "flujo {indice}");
        }
    }

    #[test]
    fn dimensiones_sps_extrae_tamano_visible_sin_decodificar() {
        let dims = dimensiones_sps(FLUJOS[0]).expect("SPS válido");
        assert_eq!(dims, vec![(48, 32)]);
    }
}
