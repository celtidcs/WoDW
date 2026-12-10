//! Integración de referencia de `copus_decoder`.
//!
//! Muestra la forma única recomendada de conectar la biblioteca desde una aplicación Rust: un
//! único módulo adaptador (`decodificacion_opus`) que encapsula `OpusDecoder`,
//! `OpusMultistreamDecoder`, el dimensionado del búfer mediante `max_frame_size_per_channel`, el
//! manejo de pérdidas (ocultación y FEC en banda con `packet_has_lbrr`), el reinicio tras saltos y
//! la propagación explícita de `OpusError` sin descartarlo en silencio.

use copus_decoder::{
    OpusDecoder, OpusError, OpusMultistreamDecoder, packet_has_lbrr, pcm_soft_clip,
};

/// Módulo adaptador de referencia que los programas que integran `copus_decoder` toman como base.
pub mod decodificacion_opus {
    use super::{OpusDecoder, OpusError, OpusMultistreamDecoder, packet_has_lbrr, pcm_soft_clip};

    /// Decodificador de un único flujo Opus (mono o estéreo) con búfer reutilizable.
    #[derive(Debug)]
    pub struct DecodificadorOpus {
        interno: OpusDecoder,
        canales: usize,
        bufer_i16: Vec<i16>,
        bufer_f32: Vec<f32>,
        memoria_recorte: [f32; 2],
    }

    impl DecodificadorOpus {
        /// Crea un decodificador para la frecuencia (8, 12, 16, 24 o 48 kHz) y canales (1 o 2).
        pub fn nuevo(frecuencia: u32, canales: usize) -> Result<Self, OpusError> {
            let interno = OpusDecoder::new(frecuencia, canales)?;
            let capacidad = interno.max_frame_size_per_channel() * canales;
            Ok(Self {
                interno,
                canales,
                bufer_i16: vec![0; capacidad],
                bufer_f32: vec![0.0; capacidad],
                memoria_recorte: [0.0; 2],
            })
        }

        /// Decodifica un paquete a muestras PCM de 16 bits entrelazadas. Un paquete vacío activa
        /// la ocultación de pérdidas.
        pub fn decodificar_i16(&mut self, paquete: &[u8], fec: bool) -> Result<&[i16], OpusError> {
            let muestras = self.interno.decode(paquete, &mut self.bufer_i16, fec)?;
            Ok(&self.bufer_i16[..muestras * self.canales])
        }

        /// Decodifica un paquete a muestras PCM en coma flotante de 32 bits entrelazadas.
        /// Si `recorte_suave` es `true`, aplica `pcm_soft_clip` conservando la memoria por canal.
        pub fn decodificar_f32(
            &mut self,
            paquete: &[u8],
            fec: bool,
            recorte_suave: bool,
        ) -> Result<&[f32], OpusError> {
            let muestras = self
                .interno
                .decode_float(paquete, &mut self.bufer_f32, fec)?;
            let total = muestras * self.canales;
            if recorte_suave && muestras > 0 {
                pcm_soft_clip(
                    &mut self.bufer_f32[..total],
                    muestras,
                    self.canales,
                    &mut self.memoria_recorte[..self.canales],
                );
            }
            Ok(&self.bufer_f32[..total])
        }

        /// Recupera un paquete perdido usando FEC en banda si `siguiente` contiene datos LBRR;
        /// en caso contrario aplica ocultación de pérdida.
        pub fn recuperar_perdida_i16(
            &mut self,
            siguiente: Option<&[u8]>,
        ) -> Result<&[i16], OpusError> {
            match siguiente {
                Some(paquete) if packet_has_lbrr(paquete)? => self.decodificar_i16(paquete, true),
                _ => self.decodificar_i16(&[], false),
            }
        }

        /// Reinicia el estado interno tras un salto en el flujo.
        pub fn reiniciar(&mut self) {
            self.interno.reset();
            self.memoria_recorte = [0.0; 2];
        }
    }

    /// Decodificador multiflujo Opus con búfer reutilizable.
    #[derive(Debug)]
    pub struct DecodificadorOpusMultiflujo {
        interno: OpusMultistreamDecoder,
        canales: usize,
        bufer_f32: Vec<f32>,
    }

    impl DecodificadorOpusMultiflujo {
        /// Crea un decodificador multiflujo con su tabla de mapeo de canales.
        pub fn nuevo(
            frecuencia: u32,
            canales: usize,
            flujos: usize,
            flujos_acoplados: usize,
            mapeo: &[u8],
        ) -> Result<Self, OpusError> {
            let interno =
                OpusMultistreamDecoder::new(frecuencia, canales, flujos, flujos_acoplados, mapeo)?;
            let capacidad = interno.max_frame_size_per_channel() * canales;
            Ok(Self {
                interno,
                canales,
                bufer_f32: vec![0.0; capacidad],
            })
        }

        /// Decodifica un paquete multiflujo a coma flotante entrelazada.
        pub fn decodificar_f32(&mut self, paquete: &[u8], fec: bool) -> Result<&[f32], OpusError> {
            let muestras = self
                .interno
                .decode_float(paquete, &mut self.bufer_f32, fec)?;
            Ok(&self.bufer_f32[..muestras * self.canales])
        }

        /// Reinicia todos los flujos internos tras un salto.
        pub fn reiniciar(&mut self) {
            self.interno.reset();
        }
    }
}

/// Paquete Opus mínimo de silencio CELT a 48 kHz de 20 ms (TOC `0xf8`, 1 trama, 2 bytes de carga).
const PAQUETE_CELT_SILENCIO: [u8; 3] = [0xf8, 0xff, 0xfe];

/// Paquete multiflujo mínimo con dos flujos mono independientes (subpaquete 0 delimitado + subpaquete 1).
const PAQUETE_MULTIFLUJO_DOS_MONO: [u8; 7] = [0xf8, 0x02, 0xff, 0xfe, 0xf8, 0xff, 0xfe];

fn main() -> Result<(), OpusError> {
    let mut dec = decodificacion_opus::DecodificadorOpus::nuevo(48_000, 2)?;
    let pcm_i16 = dec.decodificar_i16(&PAQUETE_CELT_SILENCIO, false)?;
    println!("i16 estéreo: {} muestras entrelazadas", pcm_i16.len());

    let pcm_f32 = dec.decodificar_f32(&PAQUETE_CELT_SILENCIO, false, true)?;
    println!("f32 estéreo: {} muestras entrelazadas", pcm_f32.len());

    let ocultada = dec.recuperar_perdida_i16(None)?;
    println!("ocultación: {} muestras entrelazadas", ocultada.len());
    dec.reiniciar();

    let mut ms = decodificacion_opus::DecodificadorOpusMultiflujo::nuevo(48_000, 2, 2, 0, &[0, 1])?;
    let ms_f32 = ms.decodificar_f32(&PAQUETE_MULTIFLUJO_DOS_MONO, false)?;
    println!("multiflujo f32: {} muestras entrelazadas", ms_f32.len());
    ms.reiniciar();

    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::decodificacion_opus::{DecodificadorOpus, DecodificadorOpusMultiflujo};
    use super::{OpusError, PAQUETE_CELT_SILENCIO, PAQUETE_MULTIFLUJO_DOS_MONO};

    #[test]
    fn decodifica_paquete_estereo_y_oculta_perdida() {
        let mut dec = DecodificadorOpus::nuevo(48_000, 2).expect("configuración válida");
        let trama = dec
            .decodificar_i16(&PAQUETE_CELT_SILENCIO, false)
            .expect("decodificación válida");
        // 20 ms a 48 kHz = 960 muestras por canal = 1920 muestras estéreo.
        assert_eq!(trama.len(), 960 * 2);

        let ocultada = dec
            .recuperar_perdida_i16(None)
            .expect("ocultación válida tras trama previa");
        assert_eq!(ocultada.len(), 960 * 2);

        dec.reiniciar();
        let tras_reinicio = dec
            .recuperar_perdida_i16(None)
            .expect("ocultación sin trama previa devuelve 0 muestras");
        assert!(tras_reinicio.is_empty());
    }

    #[test]
    fn decodifica_en_coma_flotante_con_y_sin_recorte_suave() {
        let mut dec = DecodificadorOpus::nuevo(48_000, 1).expect("configuración válida");
        let sin_recorte = dec
            .decodificar_f32(&PAQUETE_CELT_SILENCIO, false, false)
            .expect("decodificación f32 válida");
        assert_eq!(sin_recorte.len(), 960);
        assert!(sin_recorte.iter().all(|s| s.is_finite()));

        let con_recorte = dec
            .decodificar_f32(&PAQUETE_CELT_SILENCIO, false, true)
            .expect("decodificación f32 con recorte válida");
        assert_eq!(con_recorte.len(), 960);
        assert!(con_recorte.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn decodifica_multiflujo_dos_mono_en_estereo() {
        let mut ms = DecodificadorOpusMultiflujo::nuevo(48_000, 2, 2, 0, &[0, 1])
            .expect("configuración multiflujo válida");
        let salida = ms
            .decodificar_f32(&PAQUETE_MULTIFLUJO_DOS_MONO, false)
            .expect("paquete multiflujo válido");
        assert_eq!(salida.len(), 960 * 2);
        assert!(salida.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn rechaza_frecuencia_y_canales_invalidos_sin_panico() {
        assert_eq!(
            DecodificadorOpus::nuevo(44_100, 2).unwrap_err(),
            OpusError::InvalidArgument("sample_rate")
        );
        assert_eq!(
            DecodificadorOpus::nuevo(48_000, 0).unwrap_err(),
            OpusError::InvalidArgument("channels")
        );
    }
}
