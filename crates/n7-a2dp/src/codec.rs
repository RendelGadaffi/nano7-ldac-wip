//! Codec identification from A2DP capability IEs.

use crate::Error;

/// A2DP media codec type: SBC (the mandatory baseline).
pub const MEDIA_CODEC_SBC: u8 = 0x00;
/// A2DP media codec type: vendor-specific (non-A2DP).
pub const MEDIA_CODEC_NON_A2DP: u8 = 0xFF;

/// Bluetooth SIG company identifiers (little-endian u32 in the IE).
pub const VENDOR_SONY: u32 = 0x012D;
pub const VENDOR_APT: u32 = 0x004F;
pub const VENDOR_QUALCOMM_TECH: u32 = 0x00D7;

/// Vendor codec identifiers (little-endian u16 in the IE).
pub const LDAC_CODEC_ID: u16 = 0x00AA;
pub const APTX_CODEC_ID: u16 = 0x0001;
pub const APTX_HD_CODEC_ID: u16 = 0x0024;

/// The codecs this receiver implements, in typical preference order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Codec {
    Ldac,
    AptXHd,
    AptX,
    Sbc,
}

impl Codec {
    /// Identify the codec from the start of a capability IE.
    ///
    /// SBC IEs begin with media type `0x00`; vendor IEs with `0xFF` followed
    /// by a 4-byte LE company id and a 2-byte LE codec id.
    pub fn from_ie(ie: &[u8]) -> Result<Self, Error> {
        let (&media_type, rest) = ie.split_first().ok_or(Error::Truncated)?;
        match media_type {
            MEDIA_CODEC_SBC => Ok(Self::Sbc),
            MEDIA_CODEC_NON_A2DP => {
                if rest.len() < 6 {
                    return Err(Error::Truncated);
                }
                let vendor = le_u32(rest);
                let id = le_u16(&rest[4..]);
                match (vendor, id) {
                    (VENDOR_SONY, LDAC_CODEC_ID) => Ok(Self::Ldac),
                    (VENDOR_APT, APTX_CODEC_ID) => Ok(Self::AptX),
                    (VENDOR_QUALCOMM_TECH, APTX_HD_CODEC_ID) => Ok(Self::AptXHd),
                    _ => Err(Error::UnsupportedCodec { vendor, id }),
                }
            }
            other => Err(Error::UnsupportedMediaType(other)),
        }
    }

    /// Length of the IE prefix before codec-specific capability bytes:
    /// 1 (media type) for SBC, 7 (media type + vendor info) for vendor codecs.
    pub fn ie_prefix_len(self) -> usize {
        match self {
            Self::Sbc => 1,
            _ => 7,
        }
    }

    /// Config-file name (`"ldac"`, `"aptx-hd"`, `"aptx"`, `"sbc"`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Ldac => "ldac",
            Self::AptXHd => "aptx-hd",
            Self::AptX => "aptx",
            Self::Sbc => "sbc",
        }
    }

    /// Parse a config-file name.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "ldac" => Some(Self::Ldac),
            "aptx-hd" => Some(Self::AptXHd),
            "aptx" => Some(Self::AptX),
            "sbc" => Some(Self::Sbc),
            _ => None,
        }
    }
}

fn le_u32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn le_u16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_sbc() {
        assert_eq!(
            Codec::from_ie(&[0x00, 0x33, 0x15, 0x02, 0x35]).unwrap(),
            Codec::Sbc
        );
    }

    #[test]
    fn identifies_ldac() {
        let ie = [0xFF, 0x2D, 0x01, 0x00, 0x00, 0xAA, 0x00, 0x01, 0x30];
        assert_eq!(Codec::from_ie(&ie).unwrap(), Codec::Ldac);
    }

    #[test]
    fn identifies_aptx_family() {
        let aptx = [
            0xFF, 0x4F, 0x00, 0x00, 0x00, 0x01, 0x00, 0x02, 0x02, 0x00, 0x00,
        ];
        let hd = [
            0xFF, 0xD7, 0x00, 0x00, 0x00, 0x24, 0x00, 0x02, 0x02, 0x00, 0x00,
        ];
        assert_eq!(Codec::from_ie(&aptx).unwrap(), Codec::AptX);
        assert_eq!(Codec::from_ie(&hd).unwrap(), Codec::AptXHd);
    }

    #[test]
    fn rejects_unknown_and_truncated() {
        assert!(matches!(Codec::from_ie(&[]), Err(Error::Truncated)));
        assert!(matches!(
            Codec::from_ie(&[0xFF, 0x2D]),
            Err(Error::Truncated)
        ));
        assert!(matches!(
            Codec::from_ie(&[0x02]),
            Err(Error::UnsupportedMediaType(0x02))
        ));
        let unknown = [0xFF, 0x00, 0x00, 0x00, 0x00, 0x99, 0x99];
        assert!(matches!(
            Codec::from_ie(&unknown),
            Err(Error::UnsupportedCodec { .. })
        ));
    }

    #[test]
    fn names_round_trip() {
        for codec in [Codec::Ldac, Codec::AptXHd, Codec::AptX, Codec::Sbc] {
            assert_eq!(Codec::from_name(codec.name()), Some(codec));
        }
        assert_eq!(Codec::from_name("mp3"), None);
    }
}
