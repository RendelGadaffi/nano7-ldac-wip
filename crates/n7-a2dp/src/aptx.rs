//! aptX / aptX HD capability IEs (APT / Qualcomm vendor A2DP bindings).
//!
//! IE layout (8 bytes): `[0xFF][vendor u32 LE][codec u16 LE]
//! [sampling_freq<<4 | channel_mode]` — packed nibbles per bluez-alsa's
//! `a2dp_aptx_t` (little-endian wire layout). Both codecs share the layout.

use crate::Codec;
use crate::Error;
use crate::codec::{
    APTX_CODEC_ID, APTX_HD_CODEC_ID, MEDIA_CODEC_NON_A2DP, VENDOR_APT, VENDOR_QUALCOMM_TECH,
};

pub const FREQ_16000: u8 = 1 << 3;
pub const FREQ_32000: u8 = 1 << 2;
pub const FREQ_44100: u8 = 1 << 1;
pub const FREQ_48000: u8 = 1 << 0;

pub const CHANNEL_MONO: u8 = 1 << 0;
pub const CHANNEL_STEREO: u8 = 1 << 1;

/// aptX-family capabilities (same IE layout for aptX and aptX HD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AptxCaps {
    pub sampling_freq: u8,
    pub channel_mode: u8,
}

impl AptxCaps {
    /// Parse a full aptX or aptX HD capability IE, validating the vendor prefix
    /// against `codec`.
    pub fn parse(ie: &[u8], codec: Codec) -> Result<Self, Error> {
        let (vendor, id, name) = match codec {
            Codec::AptX => (VENDOR_APT, APTX_CODEC_ID, "aptX"),
            Codec::AptXHd => (VENDOR_QUALCOMM_TECH, APTX_HD_CODEC_ID, "aptX HD"),
            _ => {
                return Err(Error::InvalidCaps {
                    codec: "aptX",
                    reason: "not an aptX-family codec",
                });
            }
        };
        if ie.len() < 8 {
            return Err(Error::Truncated);
        }
        if ie[0] != MEDIA_CODEC_NON_A2DP {
            return Err(Error::InvalidCaps {
                codec: name,
                reason: "not a vendor IE",
            });
        }
        let got_vendor = u32::from_le_bytes([ie[1], ie[2], ie[3], ie[4]]);
        let got_id = u16::from_le_bytes([ie[5], ie[6]]);
        if got_vendor != vendor || got_id != id {
            return Err(Error::InvalidCaps {
                codec: name,
                reason: "wrong vendor info",
            });
        }
        let caps = Self {
            sampling_freq: ie[7] >> 4,
            channel_mode: ie[7] & 0x0F,
        };
        if caps.sampling_freq == 0 || caps.channel_mode == 0 {
            return Err(Error::InvalidCaps {
                codec: name,
                reason: "empty capability field",
            });
        }
        Ok(caps)
    }

    /// Serialize to an 8-byte IE for `codec`.
    pub fn to_ie(self, codec: Codec) -> Result<[u8; 8], Error> {
        let (vendor, id) = match codec {
            Codec::AptX => (VENDOR_APT, APTX_CODEC_ID),
            Codec::AptXHd => (VENDOR_QUALCOMM_TECH, APTX_HD_CODEC_ID),
            _ => {
                return Err(Error::InvalidCaps {
                    codec: "aptX",
                    reason: "not an aptX-family codec",
                });
            }
        };
        let v = vendor.to_le_bytes();
        let c = id.to_le_bytes();
        Ok([
            MEDIA_CODEC_NON_A2DP,
            v[0],
            v[1],
            v[2],
            v[3],
            c[0],
            c[1],
            (self.sampling_freq << 4) | (self.channel_mode & 0x0F),
        ])
    }

    /// Select our sink configuration: 44.1 kHz preferred, stereo over mono.
    pub fn select_sink(remote: &AptxCaps) -> Result<AptxCaps, Error> {
        let sampling_freq = [FREQ_44100, FREQ_48000, FREQ_32000, FREQ_16000]
            .into_iter()
            .find(|bit| remote.sampling_freq & bit != 0)
            .ok_or(Error::NoCommonConfig { codec: "aptX" })?;
        let channel_mode = [CHANNEL_STEREO, CHANNEL_MONO]
            .into_iter()
            .find(|bit| remote.channel_mode & bit != 0)
            .ok_or(Error::NoCommonConfig { codec: "aptX" })?;
        Ok(AptxCaps {
            sampling_freq,
            channel_mode,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: [u8; 8] = [0xFF, 0x4F, 0x00, 0x00, 0x00, 0x01, 0x00, 0x32];

    #[test]
    fn parses_and_round_trips() {
        let caps = AptxCaps::parse(&PHONE, Codec::AptX).unwrap();
        assert_eq!(caps.sampling_freq, FREQ_44100 | FREQ_48000);
        assert_eq!(caps.channel_mode, CHANNEL_STEREO);
        assert_eq!(caps.to_ie(Codec::AptX).unwrap(), PHONE);
    }

    #[test]
    fn hd_vendor_prefix() {
        let hd = [0xFF, 0xD7, 0x00, 0x00, 0x00, 0x24, 0x00, 0x32];
        let caps = AptxCaps::parse(&hd, Codec::AptXHd).unwrap();
        assert_eq!(caps.to_ie(Codec::AptXHd).unwrap(), hd);
        // Cross-matching must fail.
        assert!(AptxCaps::parse(&hd, Codec::AptX).is_err());
    }

    #[test]
    fn selects_44k_stereo() {
        let sel = AptxCaps::select_sink(&AptxCaps::parse(&PHONE, Codec::AptX).unwrap()).unwrap();
        assert_eq!(sel.sampling_freq, FREQ_44100);
        assert_eq!(sel.channel_mode, CHANNEL_STEREO);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(matches!(
            AptxCaps::parse(&PHONE[..6], Codec::AptX),
            Err(Error::Truncated)
        ));
        assert!(matches!(
            AptxCaps::parse(&PHONE, Codec::Ldac),
            Err(Error::InvalidCaps { .. })
        ));
    }
}
