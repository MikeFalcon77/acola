//! Frames: `len varint | type u8 | flags u8 | body`, where `len` counts the type, flags and body
//! bytes.

use crate::error::{Error, Result};
use crate::wire::{Reader, put_varint, varint_len};

/// Largest value of a frame's `len` field: 16 MiB.
pub const MAX_FRAME: usize = 16 << 20;

/// Frame flag bits. A body is compressed by at most one codec (D6); the other bits are reserved
/// and must be zero.
pub mod flags {
    /// The body is a flush of this lane's zstd stream.
    pub const ZSTD: u8 = 0x01;
    /// The body is compressed with the fast codec.
    pub const FAST: u8 = 0x02;
    // A decompressed body is capped at `MAX_FRAME` too; the link enforces it while
    // decompressing.

    /// Every defined bit.
    pub const KNOWN: u8 = ZSTD | FAST;
}

/// One frame of a lane, its body borrowed from the receive buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame<'a> {
    pub ty: u8,
    pub flags: u8,
    pub body: &'a [u8],
}

impl<'a> Frame<'a> {
    /// Splits the first frame off `buf`. `Ok(None)` means more bytes are needed; an oversized or
    /// malformed header is an error as soon as it is seen.
    pub fn split(buf: &'a [u8]) -> Result<Option<(Frame<'a>, usize)>> {
        let mut r = Reader::new(buf);
        let len = match r.varint() {
            Ok(len) => len,
            Err(Error::Truncated) => return Ok(None),
            Err(e) => return Err(e),
        };
        if len > MAX_FRAME as u64 {
            return Err(Error::FrameTooLarge(len));
        }
        if len < 2 {
            return Err(Error::FrameTooShort(len));
        }
        let head = buf.len() - r.remaining();
        let Ok(rest) = r.take(len as usize) else {
            return Ok(None);
        };
        let (ty, flags) = (rest[0], rest[1]);
        check_flags(flags)?;
        Ok(Some((
            Frame {
                ty,
                flags,
                body: &rest[2..],
            },
            head + len as usize,
        )))
    }

    /// Bytes this frame takes on the wire.
    pub fn encoded_len(&self) -> usize {
        header_len(self.body.len()) + self.body.len()
    }

    pub fn encode(&self, out: &mut Vec<u8>) -> Result<()> {
        put_header(out, self.ty, self.flags, self.body.len())?;
        out.extend_from_slice(self.body);
        Ok(())
    }
}

/// At most one codec bit, no reserved bits.
fn check_flags(flags: u8) -> Result<()> {
    if flags & !flags::KNOWN != 0 || flags == flags::KNOWN {
        return Err(Error::UnknownFlags(flags));
    }
    Ok(())
}

/// Bytes of a frame's header for a body of `body_len` bytes.
pub fn header_len(body_len: usize) -> usize {
    varint_len(body_len as u64 + 2) + 2
}

/// Writes a frame header for a body of `body_len` bytes that the caller sends next (e.g. a data
/// slice passed to `writev` without copying).
pub fn put_header(out: &mut Vec<u8>, ty: u8, flags: u8, body_len: usize) -> Result<()> {
    check_flags(flags)?;
    let len = body_len as u64 + 2;
    if len > MAX_FRAME as u64 {
        return Err(Error::FrameTooLarge(len));
    }
    put_varint(out, len);
    out.push(ty);
    out.push(flags);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_incomplete_and_complete() {
        let f = Frame {
            ty: 7,
            flags: flags::ZSTD,
            body: b"hello",
        };
        let mut buf = Vec::new();
        f.encode(&mut buf).unwrap();
        assert_eq!(buf.len(), f.encoded_len());
        for cut in 0..buf.len() {
            assert_eq!(Frame::split(&buf[..cut]), Ok(None), "cut {cut}");
        }
        buf.extend_from_slice(b"next");
        assert_eq!(Frame::split(&buf), Ok(Some((f, f.encoded_len()))));
    }

    #[test]
    fn limits() {
        let mut buf = Vec::new();
        put_varint(&mut buf, MAX_FRAME as u64 + 1);
        assert_eq!(
            Frame::split(&buf),
            Err(Error::FrameTooLarge(MAX_FRAME as u64 + 1))
        );
        assert_eq!(Frame::split(&[1, 0]), Err(Error::FrameTooShort(1)));
        assert_eq!(Frame::split(&[2, 1, 0x04]), Err(Error::UnknownFlags(0x04)));
        assert_eq!(Frame::split(&[2, 1, 0x03]), Err(Error::UnknownFlags(0x03)));
        assert!(put_header(&mut Vec::new(), 1, 0, MAX_FRAME - 1).is_err());
        assert_eq!(
            put_header(&mut Vec::new(), 1, 0x03, 0),
            Err(Error::UnknownFlags(0x03))
        );
        assert!(put_header(&mut Vec::new(), 1, 0, MAX_FRAME - 2).is_ok());
    }
}
