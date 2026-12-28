//! LDAC capability IE (Sony vendor A2DP binding).
//!
//! IE layout (9 bytes): `[0xFF][vendor u32 LE = 0x012D][codec u16 LE = 0x00AA]
//! [sampling_freq (low 6 bits)][channel_mode (low 3 bits)]` — bitfield order
//! per bluez-alsa's packed `a2dp_ldac_t` (little-endian wire layout).

use crate::Error;
use crate::codec::{LDAC_CODEC_ID, MEDIA_CODEC_NON_A2DP, VENDOR_SONY};

pub const FREQ_44100: u8 = 1 << 5;
pub const FREQ_48000: u8 = 1 << 4;
pub const FREQ_88200: u8 = 1 << 3;
pub const FREQ_96000: u8 = 1 << 2;
pub const FREQ_176400: u8 = 1 << 1;
pub const FREQ_192000: u8 = 1 << 0;

pub const CHANNEL_MONO: u8 = 1 << 2;
pub const CHANNEL_DUAL: u8 = 1 << 1;
pub const CHANNEL_STEREO: u8 = 1 << 0;

/// Rates our decoder (Symphonia LDAC) supports.
pub const SUPPORTED_FREQS: u8 = FREQ_44100 | FREQ_48000 | FREQ_88200 | FREQ_96000;

/// LDAC capabilities: a mask when advertised, single bits when selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LdacCaps {
    pub channel_mode: u8,
    pub sampling_freq: u8,
}

impl LdacCaps {
    /// Parse a full LDAC capability IE (including vendor prefix).
    pub fn parse(ie: &[u8]) -> Result<Self, Error> {
        if ie.len() < 9 {
            return Err(Error::Truncated);
        }
        if ie[0] != MEDIA_CODEC_NON_A2DP {
            return Err(Error::InvalidCaps {
                codec: "LDAC",
                reason: "not a vendor IE",
            });
        }
        let vendor = u32::from_le_bytes([ie[1], ie[2], ie[3], ie[4]]);
        let id = u16::from_le_bytes([ie[5], ie[6]]);
        if vendor != VENDOR_SONY || id != LDAC_CODEC_ID {
            return Err(Error::InvalidCaps {
                codec: "LDAC",
                reason: "wrong vendor info",
            });
        }
        let caps = Self {
            sampling_freq: ie[7] & 0x3F,
            channel_mode: ie[8] & 0x07,
        };
        if caps.channel_mode == 0 || caps.sampling_freq == 0 {
            return Err(Error::InvalidCaps {
                codec: "LDAC",
                reason: "empty capability field",
            });
        }
        Ok(caps)
    }

    /// Serialize to a 9-byte IE.
    pub fn to_ie(self) -> [u8; 9] {
        let v = VENDOR_SONY.to_le_bytes();
        let c = LDAC_CODEC_ID.to_le_bytes();
        [
            MEDIA_CODEC_NON_A2DP,
            v[0],
            v[1],
            v[2],
            v[3],
            c[0],
            c[1],
            self.sampling_freq,
            self.channel_mode,
        ]
    }

    /// Sample rates offered, ascending.
    pub fn rates(&self) -> Vec<u32> {
        [
            (FREQ_44100, 44_100),
            (FREQ_48000, 48_000),
            (FREQ_88200, 88_200),
            (FREQ_96000, 96_000),
            (FREQ_176400, 176_400),
            (FREQ_192000, 192_000),
        ]
        .iter()
        .filter(|(bit, _)| self.sampling_freq & bit != 0)
        .map(|(_, rate)| *rate)
        .collect()
    }

    /// Select our sink configuration from the remote source's capabilities.
    /// Prefer 44.1 kHz (Spotify native), then 48; stereo over dual over mono.
    /// Rates above 96 kHz are masked out — the decoder does not support them.
    pub fn select_sink(remote: &LdacCaps) -> Result<LdacCaps, Error> {
        let freqs = remote.sampling_freq & SUPPORTED_FREQS;
        let sampling_freq = [FREQ_44100, FREQ_48000, FREQ_88200, FREQ_96000]
            .into_iter()
            .find(|bit| freqs & bit != 0)
            .ok_or(Error::NoCommonConfig { codec: "LDAC" })?;
        let channel_mode = [CHANNEL_STEREO, CHANNEL_DUAL, CHANNEL_MONO]
            .into_iter()
            .find(|bit| remote.channel_mode & bit != 0)
            .ok_or(Error::NoCommonConfig { codec: "LDAC" })?;
        Ok(LdacCaps {
            channel_mode,
            sampling_freq,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Typical Android LDAC source: stereo+dual+mono, 44.1..96 kHz.
    const PHONE: [u8; 9] = [0xFF, 0x2D, 0x01, 0x00, 0x00, 0xAA, 0x00, 0x3C, 0x07];

    #[test]
    fn parses_typical_phone_caps() {
        let caps = LdacCaps::parse(&PHONE).unwrap();
        assert_eq!(
            caps.channel_mode,
            CHANNEL_STEREO | CHANNEL_DUAL | CHANNEL_MONO
        );
        assert_eq!(
            caps.sampling_freq,
            FREQ_44100 | FREQ_48000 | FREQ_88200 | FREQ_96000
        );
        assert_eq!(caps.rates(), vec![44_100, 48_000, 88_200, 96_000]);
    }

    #[test]
    fn ie_round_trips() {
        let caps = LdacCaps::parse(&PHONE).unwrap();
        assert_eq!(caps.to_ie(), PHONE);
    }

    #[test]
    fn selects_44k_stereo() {
        let sel = LdacCaps::select_sink(&LdacCaps::parse(&PHONE).unwrap()).unwrap();
        assert_eq!(sel.sampling_freq, FREQ_44100);
        assert_eq!(sel.channel_mode, CHANNEL_STEREO);
    }

    #[test]
    fn masks_unsupported_rates() {
        let remote = LdacCaps {
            channel_mode: CHANNEL_STEREO,
            sampling_freq: FREQ_176400 | FREQ_192000,
        };
        assert!(matches!(
            LdacCaps::select_sink(&remote),
            Err(Error::NoCommonConfig { .. })
        ));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(matches!(
            LdacCaps::parse(&PHONE[..6]),
            Err(Error::Truncated)
        ));
        let mut wrong_vendor = PHONE;
        wrong_vendor[1] = 0x00;
        assert!(matches!(
            LdacCaps::parse(&wrong_vendor),
            Err(Error::InvalidCaps { .. })
        ));
        let mut empty = PHONE;
        empty[7] = 0;
        assert!(matches!(
            LdacCaps::parse(&empty),
            Err(Error::InvalidCaps { .. })
        ));
    }
}
