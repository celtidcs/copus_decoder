//! Decodificador Opus (RFC 6716, con las correcciones de RFC 8251) en Rust puro, sin código
//! `unsafe`.
//!
//! La API pública convierte paquetes en PCM: [`OpusDecoder`] para un flujo y
//! [`OpusMultistreamDecoder`] para varios (RFC 7845). Por dentro, CELT y SILK siguen de cerca la
//! estructura de libopus.

#![forbid(unsafe_code)]

mod celt;
mod decoder;
mod entropy;
mod error;
mod multistream;
mod packet;
mod pcm;
mod silk;
#[cfg(test)]
mod test_vectors;

pub(crate) use decoder::Decoder;
pub(crate) use error::Error;
pub use multistream::OpusMultistreamDecoder;

/// Lo que se pide al decodificador interno en cada llamada a `decode` o `decode_float`.
#[derive(Debug, Clone, Copy)]
enum Request<'a> {
    /// Decodificar el paquete.
    Packet(&'a [u8]),
    /// Ocultar una pérdida.
    Loss,
    /// Recuperar la pérdida anterior con la corrección de errores de la banda del paquete.
    Fec(&'a [u8]),
}

/// Decodificador Opus de un flujo.
///
/// Convierte cada paquete en PCM entrelazado y guarda entre paquetes el estado de CELT y de
/// SILK, que no se expone.
#[derive(Debug)]
pub struct OpusDecoder {
    decoder: Decoder,
}

impl OpusDecoder {
    /// Máximo de muestras por canal de un paquete a 48 kHz (120 ms).
    pub const MAX_FRAME_SIZE_48K: usize = Decoder::MAX_FRAME_SIZE_48K;

    /// Crea un decodificador con frecuencia de salida `sample_rate` y `channels` canales.
    ///
    /// # Errores
    ///
    /// `InvalidArgument("sample_rate")` si la frecuencia no es 8000, 12000, 16000, 24000 ni
    /// 48000, e `InvalidArgument("channels")` si los canales no son 1 ni 2.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use copus_decoder::OpusDecoder;
    ///
    /// let decoder = OpusDecoder::new(48_000, 2)?;
    /// # let _ = decoder;
    /// # Ok::<(), copus_decoder::OpusError>(())
    /// ```
    pub fn new(sample_rate: u32, channels: usize) -> Result<Self, OpusError> {
        let channels =
            u8::try_from(channels).map_err(|_| OpusError::InvalidArgument("channels"))?;
        let decoder = Decoder::new(sample_rate, channels).map_err(OpusError::from)?;

        Ok(Self { decoder })
    }

    /// Máximo de muestras por canal de un paquete a la frecuencia de salida (120 ms).
    pub fn max_frame_size_per_channel(&self) -> usize {
        self.decoder.max_frame_size_per_channel()
    }

    /// Muestras por canal del último paquete decodificado sin error (0 tras crear o reiniciar),
    /// que es lo que dura la ocultación de una pérdida.
    pub(crate) fn last_packet_duration(&self) -> usize {
        self.decoder.last_packet_duration()
    }

    /// Lo que se pide con `packet` y `fec`: con un paquete vacío, ocultar una pérdida; con `fec`,
    /// recuperar la pérdida anterior con la corrección de errores de la banda de `packet`; si no,
    /// decodificar `packet`.
    fn request(packet: &[u8], fec: bool) -> Request<'_> {
        if packet.is_empty() {
            Request::Loss
        } else if fec {
            Request::Fec(packet)
        } else {
            Request::Packet(packet)
        }
    }

    /// Atiende `request` con el decodificador interno, escribiendo PCM `i16` en `pcm`.
    fn run(&mut self, request: Request<'_>, pcm: &mut [i16]) -> Result<usize, Error> {
        match request {
            Request::Packet(packet) => self.decoder.decode(Some(packet), pcm),
            Request::Loss => self.decoder.decode(None, pcm),
            Request::Fec(packet) => self.decoder.decode_fec(packet, pcm),
        }
    }

    /// Atiende `request` con el decodificador interno, escribiendo PCM `f32` en `pcm`.
    fn run_float(&mut self, request: Request<'_>, pcm: &mut [f32]) -> Result<usize, Error> {
        match request {
            Request::Packet(packet) => self.decoder.decode_float(Some(packet), pcm),
            Request::Loss => self.decoder.decode_float(None, pcm),
            Request::Fec(packet) => self.decoder.decode_fec_float(packet, pcm),
        }
    }

    /// Decodifica un paquete en PCM `i16`, entrelazado si hay dos canales, y devuelve las
    /// muestras por canal.
    ///
    /// Un `packet` vacío oculta una pérdida a partir del estado anterior. Con `fec` a `true`,
    /// `packet` es el paquete que sigue a una pérdida y se usa su corrección de errores de la
    /// banda (FEC: tramas LBRR de SILK) para recuperar la pérdida, como `decode_fec` en libopus:
    /// la salida dura lo que el último paquete decodificado, y si `packet` no trae con qué
    /// recuperarla, se oculta. Después hay que decodificar `packet` otra vez con `fec` a `false`.
    /// [`packet_has_lbrr`] dice si `packet` trae FEC. En la decodificación normal se pasa `false`.
    ///
    /// # Errores
    ///
    /// `InvalidPacket` si el paquete no es válido, `BufferTooSmall` si la trama no cabe en `pcm`
    /// e `InternalError` si se llega a un estado interno no previsto.
    ///
    /// # Examples
    ///
    /// ```rust,no_run
    /// use copus_decoder::OpusDecoder;
    ///
    /// let mut decoder = OpusDecoder::new(48_000, 2)?;
    /// let packet = std::fs::read("frame.opus")?;
    /// let mut pcm = vec![0i16; 960 * 2];
    /// let samples = decoder.decode(&packet, &mut pcm, false)?;
    /// # let _ = samples;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn decode(
        &mut self,
        packet: &[u8],
        pcm: &mut [i16],
        fec: bool,
    ) -> Result<usize, OpusError> {
        self.run(Self::request(packet, fec), pcm)
            .map_err(OpusError::from)
    }

    /// Decodifica un paquete en PCM `f32` normalizado (con rango nominal `[-1, 1]`, sin recorte
    /// suave ni cuantización a 16 bits, como `opus_decode_float` de libopus), entrelazado si hay
    /// dos canales; por lo demás, como [`OpusDecoder::decode`].
    ///
    /// # Errores
    ///
    /// Los de [`OpusDecoder::decode`].
    ///
    /// # Examples
    ///
    /// ```rust,no_run
    /// use copus_decoder::OpusDecoder;
    ///
    /// let mut decoder = OpusDecoder::new(48_000, 1)?;
    /// let packet = std::fs::read("frame.opus")?;
    /// let mut pcm = vec![0.0f32; 960];
    /// let samples = decoder.decode_float(&packet, &mut pcm, false)?;
    /// # let _ = samples;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn decode_float(
        &mut self,
        packet: &[u8],
        pcm: &mut [f32],
        fec: bool,
    ) -> Result<usize, OpusError> {
        self.run_float(Self::request(packet, fec), pcm)
            .map_err(OpusError::from)
    }

    /// Vuelve al estado recién creado, por ejemplo tras un salto en el flujo.
    pub fn reset(&mut self) {
        self.decoder.reset();
    }

    /// Estado final del decodificador de rango tras el último paquete, el que libopus da con
    /// `OPUS_GET_FINAL_RANGE` para comprobar la conformidad.
    pub fn final_range(&self) -> u32 {
        self.decoder.final_range()
    }

    /// Particiones recursivas de la última trama CELT (para depurar).
    #[doc(hidden)]
    pub fn last_split_count(&self) -> usize {
        self.decoder.last_split_count()
    }

    /// Memoria del filtro de deénfasis del canal 0 (para depurar).
    #[doc(hidden)]
    pub fn deemph_mem(&self) -> f32 {
        self.decoder.deemph_mem()
    }

    /// Si la última trama CELT era transitoria (para depurar).
    #[doc(hidden)]
    pub fn last_is_transient(&self) -> bool {
        self.decoder.last_is_transient()
    }

    /// Si el último paquete llevaba redundancia CELT en una trama SILK (para depurar).
    #[doc(hidden)]
    pub fn last_had_redundancy(&self) -> bool {
        self.decoder.last_had_redundancy()
    }

    /// Si esa redundancia era de transición de CELT a SILK (para depurar).
    #[doc(hidden)]
    pub fn last_celt_to_silk(&self) -> bool {
        self.decoder.last_celt_to_silk()
    }
}

/// Si `packet` trae información de corrección de errores de la banda (FEC: tramas LBRR de SILK)
/// con la que recuperar el paquete anterior, si se perdió. Es lo que consulta `opus_demo` de
/// libopus antes de pedir la recuperación (`opus_packet_has_lbrr`). Los paquetes solo CELT nunca
/// la traen.
///
/// # Errores
///
/// `InvalidPacket` si el paquete no es válido.
///
/// # Examples
///
/// ```rust
/// // Configuración 1 (SILK de banda estrecha, 20 ms), mono: el segundo bit alto de la trama es
/// // el indicador LBRR.
/// assert!(copus_decoder::packet_has_lbrr(&[0x08, 0b0100_0000])?);
/// assert!(!copus_decoder::packet_has_lbrr(&[0x08, 0b1000_0000])?);
/// # Ok::<(), copus_decoder::OpusError>(())
/// ```
pub fn packet_has_lbrr(packet: &[u8]) -> Result<bool, OpusError> {
    packet::has_lbrr(packet).map_err(OpusError::from)
}

/// Aplica el recorte suave de libopus (`opus_pcm_soft_clip`) a una trama PCM en coma flotante
/// entrelazada de `frame_samples` muestras por canal y `channels` canales, conservando la memoria
/// por canal entre tramas consecutivas en `declip_mem`.
///
/// [`OpusDecoder::decode`] lo aplica automáticamente antes de convertir a `i16`;
/// [`OpusDecoder::decode_float`] no lo aplica, igual que `opus_decode_float`, para que el llamador
/// decida si desea usarlo sobre su búfer en coma flotante.
pub fn pcm_soft_clip(
    pcm: &mut [f32],
    frame_samples: usize,
    channels: usize,
    declip_mem: &mut [f32],
) {
    pcm::soft_clip(pcm, frame_samples, channels, declip_mem);
}

/// Errores de la API pública. Los mensajes de `Display` se conservan en inglés, como en la
/// versión original, porque hay usuarios que pueden depender de ellos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OpusError {
    /// El paquete está mal formado o es incoherente.
    #[error("invalid packet")]
    InvalidPacket,
    /// El decodificador ha llegado a un estado interno no previsto.
    #[error("internal error")]
    InternalError,
    /// La trama decodificada no cabe en el búfer de salida.
    #[error("buffer too small")]
    BufferTooSmall,
    /// Un argumento no es válido; lleva el nombre del parámetro.
    #[error("invalid argument: {0}")]
    InvalidArgument(&'static str),
}

impl From<Error> for OpusError {
    fn from(value: Error) -> Self {
        match value {
            Error::InvalidSampleRate(_) => Self::InvalidArgument("sample_rate"),
            Error::InvalidChannels(_) => Self::InvalidArgument("channels"),
            Error::BadPacket => Self::InvalidPacket,
            Error::OutputTooSmall { .. } => Self::BufferTooSmall,
            Error::NotImplemented => Self::InternalError,
        }
    }
}
