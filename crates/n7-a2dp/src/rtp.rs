//! RTP (RFC 3550) + A2DP media payload parsing.
//!
//! A2DP media packets: 12-byte RTP header (+ optional CSRCs / extension),
//! then a 1-byte media payload header whose low nibble counts the codec
//! frames that follow (SBC and LDAC both use this framing).

use crate::Error;

/// The RTP fields we act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RtpHeader {
    pub marker: bool,
    pub payload_type: u8,
    pub sequence: u16,
    pub timestamp: u32,
    pub ssrc: u32,
}

/// Parse an RTP packet, returning the header and the payload that follows
/// all CSRCs and any header extension.
pub fn parse(packet: &[u8]) -> Result<(RtpHeader, &[u8]), Error> {
    if packet.len() < 12 {
        return Err(Error::Truncated);
    }
    let b0 = packet[0];
    if b0 >> 6 != 2 {
        return Err(Error::BadRtp("version != 2"));
    }
    if b0 & 0x20 != 0 {
        return Err(Error::BadRtp("padding not used by A2DP"));
    }
    let has_extension = b0 & 0x10 != 0;
    let csrc_count = usize::from(b0 & 0x0F);
    let mut offset = 12 + 4 * csrc_count;
    if packet.len() < offset {
        return Err(Error::Truncated);
    }
    if has_extension {
        if packet.len() < offset + 4 {
            return Err(Error::Truncated);
        }
        let ext_words = u16::from_be_bytes([packet[offset + 2], packet[offset + 3]]) as usize;
        offset += 4 + 4 * ext_words;
        if packet.len() < offset {
            return Err(Error::Truncated);
        }
    }
    let header = RtpHeader {
        marker: packet[1] & 0x80 != 0,
        payload_type: packet[1] & 0x7F,
        sequence: u16::from_be_bytes([packet[2], packet[3]]),
        timestamp: u32::from_be_bytes([packet[4], packet[5], packet[6], packet[7]]),
        ssrc: u32::from_be_bytes([packet[8], packet[9], packet[10], packet[11]]),
    };
    Ok((header, &packet[offset..]))
}

/// A2DP media payload: frame count + the concatenated codec frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaPayload<'a> {
    pub frame_count: u8,
    pub frames: &'a [u8],
}

/// Strip the 1-byte A2DP media payload header from an RTP payload.
pub fn a2dp_payload(rtp_payload: &[u8]) -> Result<MediaPayload<'_>, Error> {
    let (&first, frames) = rtp_payload.split_first().ok_or(Error::Truncated)?;
    Ok(MediaPayload {
        frame_count: first & 0x0F,
        frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(extra: &[u8]) -> Vec<u8> {
        let mut p = vec![
            0x80, 0x60, 0x00, 0x01, 0x00, 0x00, 0x03, 0xE8, 0xDE, 0xAD, 0xBE, 0xEF,
        ];
        p.extend_from_slice(extra);
        p
    }

    #[test]
    fn parses_minimal_packet() {
        let p = packet(&[0x02, 0xAA, 0xBB]);
        let (h, payload) = parse(&p).unwrap();
        assert_eq!(h.sequence, 1);
        assert_eq!(h.timestamp, 1000);
        assert_eq!(h.ssrc, 0xDEADBEEF);
        assert!(!h.marker);
        assert_eq!(h.payload_type, 0x60);
        assert_eq!(payload, &[0x02, 0xAA, 0xBB]);
    }

    #[test]
    fn skips_csrcs_and_extension() {
        // Two CSRCs, then an extension of one 32-bit word.
        let mut p = packet(&[]);
        p[0] = 0x92; // V=2, X=1, CC=2
        p.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 2]); // CSRCs
        p.extend_from_slice(&[0xBE, 0xDE, 0x00, 0x01, 0, 0, 0, 0]); // ext header + 1 word
        p.extend_from_slice(&[0x01, 0xAA]);
        let (_, payload) = parse(&p).unwrap();
        assert_eq!(payload, &[0x01, 0xAA]);
    }

    #[test]
    fn extracts_frame_count() {
        let mp = a2dp_payload(&[0x03, 0xAA, 0x01, 0xAA, 0x02, 0xAA, 0x03]).unwrap();
        assert_eq!(mp.frame_count, 3);
        assert_eq!(mp.frames.len(), 6);
        assert!(a2dp_payload(&[]).is_err());
    }

    #[test]
    fn rejects_malformed() {
        assert!(matches!(parse(&[0x80; 11]), Err(Error::Truncated)));
        let mut bad_version = packet(&[]);
        bad_version[0] = 0x40; // V=1
        assert!(matches!(parse(&bad_version), Err(Error::BadRtp(_))));
        let mut padded = packet(&[]);
        padded[0] = 0xA0;
        assert!(matches!(parse(&padded), Err(Error::BadRtp(_))));
        let mut short_csrc = packet(&[]);
        short_csrc[0] = 0x8F; // CC=15, no CSRC bytes present
        assert!(matches!(parse(&short_csrc), Err(Error::Truncated)));
    }
}
