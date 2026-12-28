//! The media hot path, as a pure component: RTP packet in, PCM out.
//!
//! The fd reader in the daemon is a thin I/O shell around [`Pipeline`];
//! everything that can fail on malformed input is handled here and tested
//! with golden streams on the host — no hardware needed.
//!
//! Also home to codec negotiation helpers: picking our configuration from
//! the remote's capabilities, and deriving the stream format from the
//! negotiated configuration IE.

#![forbid(unsafe_code)]

use n7_a2dp::Codec;
use n7_a2dp::rtp;
use n7_codec::Decoder;
use n7_codec::split::{LdacFrames, SbcFrames, aptx_block_size, aptx_whole_blocks};

/// Pipeline errors (malformed packets). Decode failures are counted in
/// [`Stats`] and skipped — one bad frame must never kill the stream.
#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    #[error(transparent)]
    A2dp(#[from] n7_a2dp::Error),
    #[error(transparent)]
    Codec(#[from] n7_codec::CodecError),
}

/// Counters for logs and the UI's status chip.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub packets: u64,
    pub frames: u64,
    pub samples: u64,
    pub seq_gaps: u64,
    pub decode_errors: u64,
}

/// RTP → frames → PCM for one negotiated codec.
pub struct Pipeline {
    codec: Codec,
    decoder: Decoder,
    last_seq: Option<u16>,
    scratch: Vec<i16>,
    pub stats: Stats,
}

impl Pipeline {
    pub fn new(codec: Codec) -> Result<Self, TransportError> {
        Ok(Self {
            codec,
            decoder: Decoder::new(codec)?,
            last_seq: None,
            scratch: Vec::new(),
            stats: Stats::default(),
        })
    }

    pub fn codec(&self) -> Codec {
        self.codec
    }

    /// Process one RTP packet, appending decoded interleaved i16 to `out`.
    pub fn process(&mut self, packet: &[u8], out: &mut Vec<i16>) -> Result<(), TransportError> {
        let (header, payload) = rtp::parse(packet)?;
        if let Some(prev) = self.last_seq
            && header.sequence != prev.wrapping_add(1)
        {
            self.stats.seq_gaps += 1;
            self.decoder.reset();
        }
        self.last_seq = Some(header.sequence);
        let media = rtp::a2dp_payload(payload)?;
        self.stats.packets += 1;

        match self.codec {
            Codec::Ldac => self.decode_frames(LdacFrames::new(media.frames), out),
            Codec::Sbc => self.decode_frames(SbcFrames::new(media.frames), out),
            Codec::AptX | Codec::AptXHd => {
                let block = aptx_block_size(self.codec).unwrap_or(4);
                let payload = aptx_whole_blocks(media.frames, block);
                for chunk in payload.chunks(64 * block) {
                    self.decode_one(chunk, out);
                }
            }
        }
        Ok(())
    }

    fn decode_frames<'a>(&mut self, frames: impl Iterator<Item = &'a [u8]>, out: &mut Vec<i16>) {
        for frame in frames {
            self.decode_one(frame, out);
        }
    }

    fn decode_one(&mut self, frame: &[u8], out: &mut Vec<i16>) {
        match self.decoder.decode(frame, &mut self.scratch) {
            Ok(info) => {
                self.stats.frames += 1;
                self.stats.samples +=
                    (info.samples_per_channel * usize::from(info.channels)) as u64;
                out.extend_from_slice(&self.scratch);
            }
            Err(_) => self.stats.decode_errors += 1,
        }
    }
}

/// Pick our sink configuration from the remote source's capability IE,
/// honoring our codec preference order. Returns the selected IE bytes to
/// reply to BlueZ's `SelectConfiguration`, or `None` if nothing matches.
pub fn select_configuration(preference: &[Codec], remote_ie: &[u8]) -> Option<Vec<u8>> {
    let codec = Codec::from_ie(remote_ie).ok()?;
    if !preference.contains(&codec) {
        return None;
    }
    match codec {
        Codec::Sbc => {
            let remote = n7_a2dp::sbc::SbcCaps::parse(remote_ie).ok()?;
            Some(
                n7_a2dp::sbc::SbcCaps::select_sink(&remote)
                    .ok()?
                    .to_ie()
                    .to_vec(),
            )
        }
        Codec::Ldac => {
            let remote = n7_a2dp::ldac::LdacCaps::parse(remote_ie).ok()?;
            Some(
                n7_a2dp::ldac::LdacCaps::select_sink(&remote)
                    .ok()?
                    .to_ie()
                    .to_vec(),
            )
        }
        Codec::AptX | Codec::AptXHd => {
            let remote = n7_a2dp::aptx::AptxCaps::parse(remote_ie, codec).ok()?;
            Some(
                n7_a2dp::aptx::AptxCaps::select_sink(&remote)
                    .ok()?
                    .to_ie(codec)
                    .ok()?
                    .to_vec(),
            )
        }
    }
}

/// Derive (sample_rate, channels) from a negotiated configuration IE.
pub fn stream_format(codec: Codec, config_ie: &[u8]) -> Option<(u32, u8)> {
    match codec {
        Codec::Sbc => {
            let caps = n7_a2dp::sbc::SbcCaps::parse(config_ie).ok()?;
            let rate = *caps.rates().first()?;
            let channels = if caps.channel & n7_a2dp::sbc::CHANNEL_MONO != 0 {
                1
            } else {
                2
            };
            Some((rate, channels))
        }
        Codec::Ldac => {
            let caps = n7_a2dp::ldac::LdacCaps::parse(config_ie).ok()?;
            let rate = *caps.rates().first()?;
            let channels = if caps.channel_mode & n7_a2dp::ldac::CHANNEL_MONO != 0 {
                1
            } else {
                2
            };
            Some((rate, channels))
        }
        Codec::AptX | Codec::AptXHd => {
            let caps = n7_a2dp::aptx::AptxCaps::parse(config_ie, codec).ok()?;
            let rate = [
                (n7_a2dp::aptx::FREQ_44100, 44100u32),
                (n7_a2dp::aptx::FREQ_48000, 48000),
                (n7_a2dp::aptx::FREQ_32000, 32000),
                (n7_a2dp::aptx::FREQ_16000, 16000),
            ]
            .iter()
            .find(|(bit, _)| caps.sampling_freq & bit != 0)
            .map(|(_, r)| *r)?;
            let channels = if caps.channel_mode & n7_a2dp::aptx::CHANNEL_MONO != 0 {
                1
            } else {
                2
            };
            Some((rate, channels))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use n7_a2dp::{aptx::AptxCaps, ldac::LdacCaps, sbc::SbcCaps};

    fn ldac_phone_ie() -> Vec<u8> {
        LdacCaps {
            channel_mode: 0x07,
            sampling_freq: 0x3C,
        }
        .to_ie()
        .to_vec()
    }

    #[test]
    fn selects_ldac_44k_stereo() {
        let sel = select_configuration(&[Codec::Ldac, Codec::Sbc], &ldac_phone_ie()).unwrap();
        let caps = LdacCaps::parse(&sel).unwrap();
        assert_eq!(caps.sampling_freq, n7_a2dp::ldac::FREQ_44100);
        assert_eq!(caps.channel_mode, n7_a2dp::ldac::CHANNEL_STEREO);
        assert_eq!(stream_format(Codec::Ldac, &sel), Some((44100, 2)));
    }

    #[test]
    fn preference_order_is_honored() {
        let sbc_ie = SbcCaps {
            freq: 0x03,
            channel: 0x03,
            blocks: 0x01,
            subbands: 0x01,
            alloc: 0x01,
            min_bitpool: 2,
            max_bitpool: 53,
        }
        .to_ie();
        // SBC offered, but we only want LDAC:
        assert!(select_configuration(&[Codec::Ldac], &sbc_ie).is_none());
        let sel = select_configuration(&[Codec::Sbc], &sbc_ie).unwrap();
        assert_eq!(stream_format(Codec::Sbc, &sel), Some((44100, 2)));
    }

    #[test]
    fn aptx_hd_selection_and_format() {
        let ie = AptxCaps {
            sampling_freq: 0x03,
            channel_mode: 0x02,
        }
        .to_ie(Codec::AptXHd)
        .unwrap();
        let sel = select_configuration(&[Codec::AptXHd], &ie).unwrap();
        assert_eq!(stream_format(Codec::AptXHd, &sel), Some((44100, 2)));
    }

    #[test]
    fn unknown_codec_is_none() {
        assert!(select_configuration(&[Codec::Ldac], &[0x02, 0x00]).is_none());
        assert!(select_configuration(&[Codec::Ldac], &[]).is_none());
    }

    #[test]
    fn mono_formats() {
        let ie = LdacCaps {
            channel_mode: n7_a2dp::ldac::CHANNEL_MONO,
            sampling_freq: n7_a2dp::ldac::FREQ_48000,
        }
        .to_ie();
        assert_eq!(stream_format(Codec::Ldac, &ie), Some((48000, 1)));
    }
}

/// Human-readable status chip for the UI, e.g. "LDAC · 44.1 kHz".
pub fn codec_label(codec: Codec, config_ie: &[u8]) -> String {
    let rate = stream_format(codec, config_ie).map(|(r, _)| r);
    let name = match codec {
        Codec::Ldac => "LDAC",
        Codec::AptXHd => "aptX HD",
        Codec::AptX => "aptX",
        Codec::Sbc => "SBC",
    };
    match rate {
        Some(r) if r % 1000 == 0 => format!("{name} · {} kHz", r / 1000),
        Some(r) => format!("{name} · {:.1} kHz", r as f32 / 1000.0),
        None => name.to_string(),
    }
}

#[cfg(test)]
mod label_tests {
    use super::*;

    #[test]
    fn labels() {
        let ie = n7_a2dp::ldac::LdacCaps {
            channel_mode: n7_a2dp::ldac::CHANNEL_STEREO,
            sampling_freq: n7_a2dp::ldac::FREQ_44100,
        }
        .to_ie();
        assert_eq!(codec_label(Codec::Ldac, &ie), "LDAC · 44.1 kHz");
        let ie48 = n7_a2dp::ldac::LdacCaps {
            channel_mode: n7_a2dp::ldac::CHANNEL_STEREO,
            sampling_freq: n7_a2dp::ldac::FREQ_48000,
        }
        .to_ie();
        assert_eq!(codec_label(Codec::Ldac, &ie48), "LDAC · 48 kHz");
        assert_eq!(codec_label(Codec::Sbc, &[]), "SBC");
    }
}
