//! SBC capability IE (A2DP spec §4.3.2): the mandatory baseline codec.
//!
//! IE layout (5 bytes): `[0x00][freq<<4 | channel][blocks<<4 | subbands<<2 | alloc]
//! [min_bitpool][max_bitpool]`. Bit constants below are the *nibble-local*
//! flag values, matching the spec tables.

use crate::Error;

pub const FREQ_16000: u8 = 1 << 3;
pub const FREQ_32000: u8 = 1 << 2;
pub const FREQ_44100: u8 = 1 << 1;
pub const FREQ_48000: u8 = 1 << 0;

pub const CHANNEL_MONO: u8 = 1 << 3;
pub const CHANNEL_DUAL: u8 = 1 << 2;
pub const CHANNEL_STEREO: u8 = 1 << 1;
pub const CHANNEL_JOINT_STEREO: u8 = 1 << 0;

pub const BLOCKS_4: u8 = 1 << 3;
pub const BLOCKS_8: u8 = 1 << 2;
pub const BLOCKS_12: u8 = 1 << 1;
pub const BLOCKS_16: u8 = 1 << 0;

pub const SUBBANDS_4: u8 = 1 << 1;
pub const SUBBANDS_8: u8 = 1 << 0;

pub const ALLOC_SNR: u8 = 1 << 1;
pub const ALLOC_LOUDNESS: u8 = 1 << 0;

/// Bitpool ceiling we advertise. 53 is the A2DP high-quality joint-stereo
/// value at 44.1 kHz; higher (SBC XQ) buys little and risks source quirks.
pub const MAX_BITPOOL: u8 = 53;

/// SBC capabilities, either a capability mask (multiple bits per field) or a
/// selected configuration (exactly one bit per field).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SbcCaps {
    pub freq: u8,
    pub channel: u8,
    pub blocks: u8,
    pub subbands: u8,
    pub alloc: u8,
    pub min_bitpool: u8,
    pub max_bitpool: u8,
}

impl SbcCaps {
    /// Parse a full SBC capability IE (including the leading `0x00`).
    pub fn parse(ie: &[u8]) -> Result<Self, Error> {
        if ie.len() < 5 {
            return Err(Error::Truncated);
        }
        if ie[0] != crate::codec::MEDIA_CODEC_SBC {
            return Err(Error::InvalidCaps {
                codec: "SBC",
                reason: "not an SBC IE",
            });
        }
        let caps = Self {
            freq: ie[1] >> 4,
            channel: ie[1] & 0x0F,
            blocks: ie[2] >> 4,
            subbands: (ie[2] >> 2) & 0x03,
            alloc: ie[2] & 0x03,
            min_bitpool: ie[3],
            max_bitpool: ie[4],
        };
        if caps.freq == 0
            || caps.channel == 0
            || caps.blocks == 0
            || caps.subbands == 0
            || caps.alloc == 0
        {
            return Err(Error::InvalidCaps {
                codec: "SBC",
                reason: "empty capability field",
            });
        }
        if caps.min_bitpool < 2 || caps.max_bitpool < caps.min_bitpool {
            return Err(Error::InvalidCaps {
                codec: "SBC",
                reason: "bad bitpool range",
            });
        }
        Ok(caps)
    }

    /// Serialize back to a 5-byte IE.
    pub fn to_ie(self) -> [u8; 5] {
        [
            crate::codec::MEDIA_CODEC_SBC,
            (self.freq << 4) | (self.channel & 0x0F),
            (self.blocks << 4) | ((self.subbands & 0x03) << 2) | (self.alloc & 0x03),
            self.min_bitpool,
            self.max_bitpool,
        ]
    }

    /// Sample rates offered, ascending.
    pub fn rates(&self) -> Vec<u32> {
        [
            (FREQ_16000, 16_000),
            (FREQ_32000, 32_000),
            (FREQ_44100, 44_100),
            (FREQ_48000, 48_000),
        ]
        .iter()
        .filter(|(bit, _)| self.freq & bit != 0)
        .map(|(_, rate)| *rate)
        .collect()
    }

    /// Select our sink configuration from the remote source's capabilities.
    ///
    /// Preferences: 44.1 kHz (Spotify's native rate, no resample), joint
    /// stereo, 16 blocks, 8 subbands, loudness allocation, bitpool up to 53.
    /// The returned caps have exactly one bit set per field; the bitpool
    /// range stays open (2..=selected) so the source can adapt per frame.
    pub fn select_sink(remote: &SbcCaps) -> Result<SbcCaps, Error> {
        // First match in preference order wins.
        let pick = |prefs: &[u8], theirs: u8| prefs.iter().copied().find(|bit| theirs & bit != 0);
        let freq = pick(
            &[FREQ_44100, FREQ_48000, FREQ_32000, FREQ_16000],
            remote.freq,
        )
        .ok_or(Error::NoCommonConfig { codec: "SBC" })?;
        let channel = pick(
            &[
                CHANNEL_JOINT_STEREO,
                CHANNEL_STEREO,
                CHANNEL_DUAL,
                CHANNEL_MONO,
            ],
            remote.channel,
        )
        .ok_or(Error::NoCommonConfig { codec: "SBC" })?;
        let blocks = pick(&[BLOCKS_16, BLOCKS_12, BLOCKS_8, BLOCKS_4], remote.blocks)
            .ok_or(Error::NoCommonConfig { codec: "SBC" })?;
        let subbands = pick(&[SUBBANDS_8, SUBBANDS_4], remote.subbands)
            .ok_or(Error::NoCommonConfig { codec: "SBC" })?;
        let alloc = pick(&[ALLOC_LOUDNESS, ALLOC_SNR], remote.alloc)
            .ok_or(Error::NoCommonConfig { codec: "SBC" })?;
        let max_bitpool = remote.max_bitpool.min(MAX_BITPOOL);
        if max_bitpool < 2 {
            return Err(Error::NoCommonConfig { codec: "SBC" });
        }
        Ok(SbcCaps {
            freq,
            channel,
            blocks,
            subbands,
            alloc,
            min_bitpool: 2,
            max_bitpool,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Typical Android source: 44.1+48 kHz, stereo+joint, 16 blocks,
    /// 8 subbands, loudness, bitpool 2..53.
    const PHONE: [u8; 5] = [0x00, 0x33, 0x15, 0x02, 0x35];

    #[test]
    fn parses_typical_phone_caps() {
        let caps = SbcCaps::parse(&PHONE).unwrap();
        assert_eq!(caps.freq, FREQ_44100 | FREQ_48000);
        assert_eq!(caps.channel, CHANNEL_STEREO | CHANNEL_JOINT_STEREO);
        assert_eq!(caps.blocks, BLOCKS_16);
        assert_eq!(caps.subbands, SUBBANDS_8);
        assert_eq!(caps.alloc, ALLOC_LOUDNESS);
        assert_eq!((caps.min_bitpool, caps.max_bitpool), (2, 53));
        assert_eq!(caps.rates(), vec![44_100, 48_000]);
    }

    #[test]
    fn ie_round_trips() {
        let caps = SbcCaps::parse(&PHONE).unwrap();
        assert_eq!(caps.to_ie(), PHONE);
    }

    #[test]
    fn selects_44k_joint_stereo() {
        let remote = SbcCaps::parse(&PHONE).unwrap();
        let sel = SbcCaps::select_sink(&remote).unwrap();
        assert_eq!(sel.freq, FREQ_44100);
        assert_eq!(sel.channel, CHANNEL_JOINT_STEREO);
        assert_eq!(sel.blocks, BLOCKS_16);
        assert_eq!(sel.subbands, SUBBANDS_8);
        assert_eq!(sel.alloc, ALLOC_LOUDNESS);
        assert_eq!(sel.max_bitpool, 53);
        // Selected configuration must be single-bit per field.
        for field in [sel.freq, sel.channel, sel.blocks, sel.subbands, sel.alloc] {
            assert_eq!(field.count_ones(), 1);
        }
    }

    #[test]
    fn falls_back_when_44k_absent() {
        let remote = SbcCaps {
            freq: FREQ_48000,
            channel: CHANNEL_STEREO,
            blocks: BLOCKS_8,
            subbands: SUBBANDS_4,
            alloc: ALLOC_SNR,
            min_bitpool: 2,
            max_bitpool: 38,
        };
        let sel = SbcCaps::select_sink(&remote).unwrap();
        assert_eq!(sel.freq, FREQ_48000);
        assert_eq!(sel.channel, CHANNEL_STEREO);
        assert_eq!(sel.blocks, BLOCKS_8);
        assert_eq!(sel.subbands, SUBBANDS_4);
        assert_eq!(sel.alloc, ALLOC_SNR);
        assert_eq!(sel.max_bitpool, 38);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(matches!(
            SbcCaps::parse(&[0x00, 0x33]),
            Err(Error::Truncated)
        ));
        assert!(matches!(
            SbcCaps::parse(&[0xFF, 0x33, 0x15, 0x02, 0x35]),
            Err(Error::InvalidCaps { .. })
        ));
        assert!(matches!(
            SbcCaps::parse(&[0x00, 0x03, 0x15, 0x02, 0x35]),
            Err(Error::InvalidCaps { .. })
        ));
        assert!(matches!(
            SbcCaps::parse(&[0x00, 0x33, 0x15, 0x40, 0x35]),
            Err(Error::InvalidCaps { .. })
        ));
        let empty = SbcCaps {
            freq: 0,
            ..SbcCaps::parse(&PHONE).unwrap()
        };
        assert!(matches!(
            SbcCaps::select_sink(&empty),
            Err(Error::NoCommonConfig { .. })
        ));
    }
}
