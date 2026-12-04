//! Wire format of the rbuild protocol: frames and messages, no I/O (design.md D5).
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
pub mod fuzz;
pub mod hello;
mod messages;
pub mod wire;

#[cfg(test)]
mod tests;

pub use class::Class;
pub use error::{Error, Result};
pub use frame::{Frame, MAX_FRAME, flags, header_len, put_header};
pub use hello::{Agreed, Offer, PROTOCOL_VERSION, negotiate};
pub use messages::*;
pub use wire::NodeRef;
