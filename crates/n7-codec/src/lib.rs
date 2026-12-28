//! Codec adapters for the nano 7 receiver: A2DP frame streams → PCM.
//!
//! Wraps the pure-Rust Symphonia decoders (LDAC, SBC, aptX/aptX HD — see
//! ADR-0003) behind one synchronous interface tuned for the transport thread:
//! reusable scratch buffers, no allocation after warm-up, interleaved `i16`
//! output ready for ALSA.
//!
//! Packet granularity differs per codec and is handled here:
//! - LDAC: exactly one frame per packet (split with [`split::LdacFrames`]).
//! - SBC: exactly one frame per packet (split with [`split::SbcFrames`]).
//! - aptX / aptX HD: any number of whole 4/6-byte blocks per packet.

#![forbid(unsafe_code)]

pub mod split;

use n7_a2dp::Codec;
use symphonia_codec_aptx::AptxDecoder;
use symphonia_codec_ldac::LdacDecoder;
use symphonia_codec_sbc::SbcDecoder;
use symphonia_core::codecs::audio::well_known::{
    CODEC_ID_APTX, CODEC_ID_APTX_HD, CODEC_ID_LDAC, CODEC_ID_SBC,
};
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia_core::packet::PacketRef;
use symphonia_core::units::{Duration, Timestamp};

/// Codec adapter errors.
#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    /// The requested codec has no decoder in this build.
    #[error("unsupported codec: {0}")]
    Unsupported(&'static str),
    /// The decoder rejected a packet (corrupt or truncated frame).
    #[error("decode error: {0}")]
    Decode(String),
}

/// What one decoded packet produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameInfo {
    pub sample_rate: u32,
    pub channels: u8,
    pub samples_per_channel: usize,
}

/// Decoders are boxed: they carry large fixed tables, and the enum should
/// stay pointer-sized. One allocation per stream, none on the hot path.
enum Inner {
    Ldac(Box<LdacDecoder>),
    Sbc(Box<SbcDecoder>),
    AptX(Box<AptxDecoder>),
}

/// One decoder instance for a negotiated codec. Not `Sync`-shared: the
/// transport thread owns it; `reset()` on stream (re)start.
pub struct Decoder {
    codec: Codec,
    inner: Inner,
    scratch: Vec<f32>,
}

impl Decoder {
    /// Instantiate the decoder for a negotiated codec.
    pub fn new(codec: Codec) -> Result<Self, CodecError> {
        let id = match codec {
            Codec::Ldac => CODEC_ID_LDAC,
            Codec::Sbc => CODEC_ID_SBC,
            Codec::AptX => CODEC_ID_APTX,
            Codec::AptXHd => CODEC_ID_APTX_HD,
        };
        let params = AudioCodecParameters {
            codec: id,
            ..Default::default()
        };
        let opts = AudioDecoderOptions::default();
        let inner = match codec {
            Codec::Ldac => Inner::Ldac(Box::new(
                LdacDecoder::try_new(&params, &opts).map_err(dec_err)?,
            )),
            Codec::Sbc => Inner::Sbc(Box::new(
                SbcDecoder::try_new(&params, &opts).map_err(dec_err)?,
            )),
            Codec::AptX | Codec::AptXHd => Inner::AptX(Box::new(
                AptxDecoder::try_new(&params, &opts).map_err(dec_err)?,
            )),
        };
        Ok(Self {
            codec,
            inner,
            scratch: Vec::new(),
        })
    }

    /// The codec this decoder was built for.
    pub fn codec(&self) -> Codec {
        self.codec
    }

    /// Reset decoder state (call when the stream restarts or discontinues).
    pub fn reset(&mut self) {
        match &mut self.inner {
            Inner::Ldac(d) => d.reset(),
            Inner::Sbc(d) => d.reset(),
            Inner::AptX(d) => d.reset(),
        }
    }

    /// Decode one packet into `out` as interleaved `i16`, reusing buffers.
    ///
    /// LDAC/SBC packets must hold exactly one frame; aptX packets any number
    /// of whole blocks. `out` is cleared first; its capacity is retained.
    pub fn decode(&mut self, packet: &[u8], out: &mut Vec<i16>) -> Result<FrameInfo, CodecError> {
        let pkt = PacketRef::new(0, Timestamp::new(0), Duration::new(0), packet);
        let buf = match &mut self.inner {
            Inner::Ldac(d) => d.decode_ref(&pkt),
            Inner::Sbc(d) => d.decode_ref(&pkt),
            Inner::AptX(d) => d.decode_ref(&pkt),
        }
        .map_err(dec_err)?;
        let spec = buf.spec();
        let info = FrameInfo {
            sample_rate: spec.rate(),
            channels: spec.channels().count() as u8,
            samples_per_channel: buf.frames(),
        };
        self.scratch.clear();
        buf.copy_to_vec_interleaved::<f32>(&mut self.scratch);
        out.clear();
        out.extend(self.scratch.iter().map(|&x| to_s16(x)));
        Ok(info)
    }
}

fn dec_err(e: symphonia_core::errors::Error) -> CodecError {
    CodecError::Decode(e.to_string())
}

/// Full-scale f32 → i16 with rounding and saturation (matches the reference
/// decode harness used by the upstream LDAC tests).
fn to_s16(x: f32) -> i16 {
    (x * 32768.0).round().clamp(-32768.0, 32767.0) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_all_codecs() {
        for codec in [Codec::Ldac, Codec::Sbc, Codec::AptX, Codec::AptXHd] {
            let dec = Decoder::new(codec).unwrap();
            assert_eq!(dec.codec(), codec);
        }
    }

    #[test]
    fn empty_packet_is_an_error_not_a_panic() {
        let mut dec = Decoder::new(Codec::Ldac).unwrap();
        let mut out = Vec::new();
        assert!(dec.decode(&[], &mut out).is_err());
    }

    #[test]
    fn s16_conversion_saturates() {
        assert_eq!(to_s16(1.0), 32767);
        assert_eq!(to_s16(-1.0), -32768);
        assert_eq!(to_s16(2.0), 32767);
        assert_eq!(to_s16(0.0), 0);
    }
}
