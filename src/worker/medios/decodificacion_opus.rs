//! Módulo adaptador único de `copus_decoder` para WoDW.
//!
//! Sigue la norma de integración de `copus_decoder` v0.3.0 (N2–N9):
//! - Es el único módulo de WoDW que importa y llama a `copus_decoder`.
//! - Dimensiona sus búferes internos con `max_frame_size_per_channel() * canales` (N4).
//! - Conserva el ciclo de vida completo: construcción validada, decodificación `i16`/`f32` con
//!   recorte suave opcional, recuperación de pérdidas con ocultación o FEC en banda y reinicio
//!   tras saltos (N3, N5).
//! - Propaga todo `OpusError` con contexto explícito sin descartarlo ni provocar pánicos (N7).

use copus_decoder::{packet_has_lbrr, pcm_soft_clip, OpusDecoder, OpusError};
use std::fmt;

/// Error producido al construir o ejecutar el decodificador Opus, con contexto de la operación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorOpus {
    contexto: &'static str,
    causa: OpusError,
}

impl ErrorOpus {
    fn nuevo(contexto: &'static str, causa: OpusError) -> Self {
        Self { contexto, causa }
    }
}

impl fmt::Display for ErrorOpus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.contexto, self.causa)
    }
}

impl std::error::Error for ErrorOpus {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.causa)
    }
}

/// Decodificador de un único flujo Opus (mono o estéreo) con búferes reutilizables dimensionados
/// por la propia biblioteca.
#[derive(Debug)]
pub struct DecodificadorOpus {
    interno: OpusDecoder,
    canales: usize,
    bufer_i16: Vec<i16>,
    bufer_f32: Vec<f32>,
    memoria_recorte: [f32; 2],
}

impl DecodificadorOpus {
    /// Crea un decodificador para `frecuencia` (8, 12, 16, 24 o 48 kHz) y `canales` (1 o 2).
    ///
    /// # Errors
    /// [`ErrorOpus`] si la frecuencia o el número de canales no son válidos para Opus.
    pub fn nuevo(frecuencia: u32, canales: usize) -> Result<Self, ErrorOpus> {
        let interno = OpusDecoder::new(frecuencia, canales)
            .map_err(|e| ErrorOpus::nuevo("inicialización de Opus", e))?;
        let capacidad = interno.max_frame_size_per_channel() * canales;
        Ok(Self {
            interno,
            canales,
            bufer_i16: vec![0; capacidad],
            bufer_f32: vec![0.0; capacidad],
            memoria_recorte: [0.0; 2],
        })
    }

    /// Capacidad máxima del búfer en muestras entrelazadas (120 ms a la frecuencia configurada).
    #[must_use]
    pub fn capacidad_muestras(&self) -> usize {
        self.bufer_f32.len()
    }

    /// Decodifica un paquete a muestras PCM de 16 bits entrelazadas. Un paquete vacío activa la
    /// ocultación de pérdidas.
    ///
    /// # Errors
    /// [`ErrorOpus`] si el paquete está dañado o falla la decodificación.
    pub fn decodificar_i16(&mut self, paquete: &[u8], fec: bool) -> Result<&[i16], ErrorOpus> {
        let muestras = self
            .interno
            .decode(paquete, &mut self.bufer_i16, fec)
            .map_err(|e| ErrorOpus::nuevo("decodificación Opus i16", e))?;
        Ok(&self.bufer_i16[..muestras * self.canales])
    }

    /// Decodifica un paquete a muestras PCM en coma flotante de 32 bits entrelazadas.
    /// Si `recorte_suave` es `true`, aplica `pcm_soft_clip` conservando la memoria por canal.
    ///
    /// # Errors
    /// [`ErrorOpus`] si el paquete está dañado o falla la decodificación.
    pub fn decodificar_f32(
        &mut self,
        paquete: &[u8],
        fec: bool,
        recorte_suave: bool,
    ) -> Result<&[f32], ErrorOpus> {
        let muestras = self
            .interno
            .decode_float(paquete, &mut self.bufer_f32, fec)
            .map_err(|e| ErrorOpus::nuevo("decodificación Opus f32", e))?;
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

    /// Recupera un paquete perdido usando FEC en banda si `siguiente` contiene datos LBRR; en
    /// caso contrario aplica ocultación de pérdida.
    ///
    /// # Errors
    /// [`ErrorOpus`] si `siguiente` no es un paquete Opus válido o falla la recuperación.
    pub fn recuperar_perdida_i16(&mut self, siguiente: Option<&[u8]>) -> Result<&[i16], ErrorOpus> {
        match siguiente {
            Some(paquete)
                if packet_has_lbrr(paquete)
                    .map_err(|e| ErrorOpus::nuevo("inspección LBRR de paquete Opus", e))? =>
            {
                self.decodificar_i16(paquete, true)
            }
            _ => self.decodificar_i16(&[], false),
        }
    }

    /// Reinicia el estado interno del decodificador y la memoria de recorte suave tras un salto.
    pub fn reiniciar(&mut self) {
        self.interno.reset();
        self.memoria_recorte = [0.0; 2];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paquete Opus mínimo de silencio CELT a 48 kHz de 20 ms (TOC `0xf8`, 1 trama, 2 bytes).
    const PAQUETE_CELT_SILENCIO: [u8; 3] = [0xf8, 0xff, 0xfe];

    /// Paquete Opus mal formado: código 3 (número arbitrario de tramas) sin octeto de cuenta.
    const PAQUETE_INVALIDO: [u8; 1] = [0xfb];

    #[test]
    fn decodifica_paquete_estereo_oculta_perdida_y_reinicia() {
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
    fn dimensiona_el_bufer_segun_frecuencia_y_canales() {
        // 120 ms a 16 kHz = 1920 muestras por canal; en estéreo, 3840 (no 5760 * 2).
        let dec_16k = DecodificadorOpus::nuevo(16_000, 2).expect("16 kHz estéreo válido");
        assert_eq!(dec_16k.capacidad_muestras(), 1_920 * 2);

        // 120 ms a 48 kHz = 5760 muestras por canal; en mono, 5760.
        let dec_48k = DecodificadorOpus::nuevo(48_000, 1).expect("48 kHz mono válido");
        assert_eq!(dec_48k.capacidad_muestras(), 5_760);
    }

    #[test]
    fn rechaza_parametros_y_paquetes_invalidos_con_contexto_sin_panico() {
        let err_frec = DecodificadorOpus::nuevo(44_100, 2).unwrap_err();
        assert_eq!(err_frec.causa, OpusError::InvalidArgument("sample_rate"));
        assert!(err_frec.to_string().contains("inicialización de Opus"));

        let err_can = DecodificadorOpus::nuevo(48_000, 0).unwrap_err();
        assert_eq!(err_can.causa, OpusError::InvalidArgument("channels"));

        let mut dec = DecodificadorOpus::nuevo(48_000, 2).expect("configuración válida");
        let err_paq = dec
            .decodificar_f32(&PAQUETE_INVALIDO, false, false)
            .unwrap_err();
        assert_eq!(err_paq.causa, OpusError::InvalidPacket);
        assert!(err_paq.to_string().contains("decodificación Opus f32"));
    }
}
