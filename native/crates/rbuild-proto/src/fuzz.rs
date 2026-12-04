//! The decoder fuzz target's body, shared by `native/fuzz` (libFuzzer) and its stable harness.

use crate::frame::header_len;
use crate::{Frame, LocalMsg, Offer, RemoteMsg};

macro_rules! check {
    ($msg:ident, $frame:expr) => {
        if let Ok(m) = $msg::decode_frame($frame) {
            // Whatever decodes must encode and decode back to itself.
            let mut buf = Vec::new();
            m.encode_frame(&mut buf)
                .expect("a decoded message fits a frame");
            assert_eq!(buf.len(), header_len(m.body_len()) + m.body_len());
            let (f, n) = Frame::split(&buf)
                .expect("valid frame")
                .expect("whole frame");
            assert_eq!(n, buf.len());
            assert_eq!($msg::decode_frame(f).as_ref(), Ok(&m));
            assert!(
                $msg::MESSAGES
                    .iter()
                    .any(|i| i.code == m.ty() && i.classes.contains(&m.priority()))
            );
        }
    };
}

/// Decodes `data` as a stream of frames: the first byte picks the direction. Panics only when a
/// decoded message fails to round-trip; malformed input must give errors.
pub fn decode_stream(data: &[u8]) {
    let Some((&dir, mut rest)) = data.split_first() else {
        return;
    };
    let _ = Offer::peek(rest);
    while let Ok(Some((frame, n))) = Frame::split(rest) {
        let _ = Offer::peek(frame.body);
        if dir & 1 == 0 {
            check!(LocalMsg, frame);
        } else {
            check!(RemoteMsg, frame);
        }
        rest = &rest[n..];
    }
}
