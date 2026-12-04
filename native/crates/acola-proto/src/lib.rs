//! Wire format of the acola protocol: frames and messages, no I/O (design.md D5).
//!
//! One table (`messages.rs`) defines every message of both directions; [`LocalMsg`] and
//! [`RemoteMsg`] encode and decode them, report their priority class (D7), and
//! `native/docs/protocol.md` is generated from the same table.

#[macro_use]
mod macros;

mod class;
pub mod docs;
mod error;
mod frame;
#[cfg(any(test, feature = "arbitrary"))]
pub mod fuzz;
pub mod hello;
mod message;
mod messages;
pub mod wire;

#[cfg(test)]
mod tests;

pub use class::Class;
pub use error::{Error, Result};
pub use frame::{Frame, MAX_FRAME, flags, header_len, put_header};
pub use hello::{Agreed, PROTOCOL_VERSION, negotiate};
pub use message::Message;
pub use messages::*;
pub use wire::NodeRef;

/// Lower-case hex: how both sides name a tree id (D24), e.g. the host's `~/.acola/work/<tree id>`.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(2 * bytes.len()), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}
