//! What both directions' message enums share; `protocol!` implements it for each.

use crate::docs::MessageInfo;
use crate::frame::{flags, header_len, put_header};
use crate::{Class, Error, Frame, Result};

pub trait Message<'a>: Sized + Clone + PartialEq + std::fmt::Debug {
    /// Which way these messages travel.
    const DIRECTION: &'static str;

    /// Every message of this direction, in table order.
    const MESSAGES: &'static [MessageInfo];

    /// This message's row of the table.
    fn info(&self) -> &'static MessageInfo;

    /// The priority class the sender queues this message in (D7).
    fn priority(&self) -> Class;

    /// Bytes of the encoded body.
    fn body_len(&self) -> usize;

    /// Appends the body only, e.g. after [`put_header`] when the caller frames it itself.
    fn encode_body(&self, out: &mut Vec<u8>);

    /// Decodes a body; tagged fields this build does not know are skipped (D5).
    fn decode(ty: u8, body: &'a [u8]) -> Result<Self>;

    /// Encodes the frame into `buf` and decodes it again: whether that gives `self` back.
    #[cfg(any(test, feature = "arbitrary"))]
    fn round_trips(&self, buf: &mut Vec<u8>) -> bool;

    /// The frame type code.
    fn ty(&self) -> u8 {
        self.info().code
    }

    /// The message's name in the protocol, e.g. `"DIR"`.
    fn name(&self) -> &'static str {
        self.info().name
    }

    /// Bytes of the whole frame.
    fn frame_len(&self) -> usize {
        let n = self.body_len();
        header_len(n) + n
    }

    /// Appends the whole frame, uncompressed.
    fn encode_frame(&self, out: &mut Vec<u8>) -> Result<()> {
        let n = self.body_len();
        out.reserve(header_len(n) + n);
        put_header(out, self.ty(), 0, n)?;
        self.encode_body(out);
        Ok(())
    }

    /// Decodes an uncompressed frame.
    fn decode_frame(frame: Frame<'a>) -> Result<Self> {
        if frame.flags & flags::KNOWN != 0 {
            return Err(Error::Compressed(frame.flags));
        }
        Self::decode(frame.ty, frame.body)
    }
}
