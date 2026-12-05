//! Errors of decoding, encoding and negotiation.

use std::fmt;

use crate::hello::{MissingMessages, VersionMismatch};

/// Why a frame or message was refused. Malformed input always ends here, never in a panic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The input ended inside a field.
    Truncated,
    /// A varint ran past 64 bits.
    VarintOverflow,
    /// A varint does not fit the field's integer type.
    IntOverflow { what: &'static str, value: u64 },
    /// A frame's length field is above [`crate::MAX_FRAME`].
    FrameTooLarge(u64),
    /// A frame's length does not cover its type and flags bytes.
    FrameTooShort(u64),
    /// Reserved frame flag bits are set.
    UnknownFlags(u8),
    /// The body is compressed; the link layer must decompress it first.
    Compressed(u8),
    /// No message of this type in this direction.
    UnknownType { direction: &'static str, ty: u8 },
    /// A field holds a value its type does not define.
    InvalidValue { what: &'static str, value: u64 },
    /// A tagged field's tag is not above the previous one's (0 before the first).
    TagOrder { tag: u64, after: u64 },
    /// A known tagged field's value does not fill its length.
    TaggedLength(u64),
    /// The peers' protocol versions do not overlap.
    IncompatibleVersion(Box<VersionMismatch>),
    /// The peer does not decode every required message.
    MissingMessages(Box<MissingMessages>),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Truncated => f.write_str("truncated input"),
            Error::VarintOverflow => f.write_str("varint longer than 64 bits"),
            Error::IntOverflow { what, value } => write!(f, "{value} does not fit {what}"),
            Error::FrameTooLarge(n) => {
                write!(
                    f,
                    "frame of {n} bytes exceeds the limit of {}",
                    crate::MAX_FRAME
                )
            }
            Error::FrameTooShort(n) => write!(f, "frame length {n} is below 2"),
            Error::UnknownFlags(x) => write!(f, "unknown frame flags {x:#04x}"),
            Error::Compressed(x) => write!(f, "frame body is compressed (flags {x:#04x})"),
            Error::UnknownType { direction, ty } => {
                write!(f, "unknown message type {ty:#04x} ({direction})")
            }
            Error::InvalidValue { what, value } => write!(f, "invalid {what}: {value}"),
            Error::TagOrder { tag, after } => write!(f, "tagged field {tag} after {after}"),
            Error::TaggedLength(tag) => write!(f, "tagged field {tag} has bytes left over"),
            Error::IncompatibleVersion(m) => m.fmt(f),
            Error::MissingMessages(m) => m.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
