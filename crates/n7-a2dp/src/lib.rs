//! A2DP signaling primitives for the nano 7 receiver.
//!
//! Pure data: codec identification, capability information elements
//! (parse / build / select), and RTP + A2DP media-payload parsing.
//! No I/O, no async, no unsafe — everything here is unit-testable on the host.
//!
//! Layouts follow the Bluetooth A2DP spec (codec-specific IEs) and the
//! vendor A2DP bindings for LDAC (Sony) and aptX/aptX HD (APT/Qualcomm),
//! cross-checked against bluez-alsa's `bluetooth-a2dp.h`.

#![forbid(unsafe_code)]

pub mod aptx;
pub mod ldac;
pub mod rtp;
pub mod sbc;

pub mod codec;
pub use codec::Codec;

/// Errors produced while parsing or negotiating A2DP data.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A capability IE or packet ended before a complete structure.
    #[error("truncated A2DP data")]
    Truncated,
    /// Media codec type byte we do not implement (e.g. AAC, ATRAC).
    #[error("unsupported media codec type {0:#04x}")]
    UnsupportedMediaType(u8),
    /// Non-A2DP vendor codec we do not implement.
    #[error("unsupported vendor codec {vendor:#06x}:{id:#06x}")]
    UnsupportedCodec { vendor: u32, id: u16 },
    /// Structurally invalid capabilities for a known codec.
    #[error("invalid {codec} capabilities: {reason}")]
    InvalidCaps {
        codec: &'static str,
        reason: &'static str,
    },
    /// Remote and local capabilities share no usable configuration.
    #[error("no common {codec} configuration")]
    NoCommonConfig { codec: &'static str },
    /// Malformed RTP packet.
    #[error("malformed RTP packet: {0}")]
    BadRtp(&'static str),
}
