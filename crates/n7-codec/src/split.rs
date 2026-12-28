//! Zero-allocation splitters for concatenated A2DP codec frames.

use n7_a2dp::Codec;
use symphonia_codec_ldac::FrameHeader as LdacHeader;
use symphonia_codec_sbc::FrameHeader as SbcHeader;

/// Iterator over consecutive LDAC frames in an A2DP media payload.
/// Stops at the first unparsable header or truncated frame.
pub struct LdacFrames<'a> {
    data: &'a [u8],
}

impl<'a> LdacFrames<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data }
    }
}

impl<'a> Iterator for LdacFrames<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        let header = LdacHeader::parse(self.data)?;
        let size = header.total_frame_size();
        if size == 0 || self.data.len() < size {
            return None;
        }
        let frame = &self.data[..size];
        self.data = &self.data[size..];
        Some(frame)
    }
}

/// Iterator over consecutive SBC frames in an A2DP media payload.
pub struct SbcFrames<'a> {
    data: &'a [u8],
}

impl<'a> SbcFrames<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data }
    }
}

impl<'a> Iterator for SbcFrames<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        let header = SbcHeader::parse(self.data)?;
        let size = header.frame_len();
        if size == 0 || self.data.len() < size {
            return None;
        }
        let frame = &self.data[..size];
        self.data = &self.data[size..];
        Some(frame)
    }
}

/// aptX block size in bytes (`None` for non-aptX codecs).
pub fn aptx_block_size(codec: Codec) -> Option<usize> {
    match codec {
        Codec::AptX => Some(4),
        Codec::AptXHd => Some(6),
        _ => None,
    }
}

/// aptX payloads must contain whole blocks; trim a trailing partial block.
pub fn aptx_whole_blocks(payload: &[u8], block_size: usize) -> &[u8] {
    let whole = payload.len() - payload.len() % block_size;
    &payload[..whole]
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER_AND_PADDING: [u8; 7] = [0xaa, 0x10, 0x0c, 0, 0, 0, 0];

    #[test]
    fn ldac_splits_two_synthetic_frames() {
        let payload = [HEADER_AND_PADDING, HEADER_AND_PADDING].concat();
        let frames: Vec<_> = LdacFrames::new(&payload).collect();
        assert_eq!(frames, vec![HEADER_AND_PADDING.as_slice(); 2]);
    }

    #[test]
    fn ldac_stops_at_truncated_tail() {
        let payload = [HEADER_AND_PADDING, HEADER_AND_PADDING].concat();
        let frames: Vec<_> = LdacFrames::new(&payload[..payload.len() - 1]).collect();
        assert_eq!(frames, vec![HEADER_AND_PADDING.as_slice()]);
    }

    #[test]
    fn ldac_rejects_garbage() {
        assert_eq!(LdacFrames::new(&[0x00, 0x01, 0x02]).count(), 0);
        assert_eq!(LdacFrames::new(&[]).count(), 0);
    }

    #[test]
    fn aptx_block_math() {
        assert_eq!(aptx_block_size(Codec::AptX), Some(4));
        assert_eq!(aptx_block_size(Codec::AptXHd), Some(6));
        assert_eq!(aptx_block_size(Codec::Ldac), None);
        assert_eq!(aptx_whole_blocks(&[0; 11], 4).len(), 8);
        assert_eq!(aptx_whole_blocks(&[0; 12], 6).len(), 12);
        assert_eq!(aptx_whole_blocks(&[0; 3], 4).len(), 0);
    }
}
