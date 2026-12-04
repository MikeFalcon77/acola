//! Version and capability negotiation in HELLO (D5, task 2.3).
//!
//! Both HELLOs start with a [`HelloHead`], whose layout never changes. A peer decodes it before
//! the rest, so a peer whose HELLO has a different layout still gets an error naming both
//! versions.

use std::fmt;

use crate::error::{Error, Result};
use crate::messages::HelloHead;
use crate::wire::{Reader, Wire};

/// Protocol version spoken by this build.
pub const PROTOCOL_VERSION: u32 = 1;

/// Oldest peer protocol version this build accepts.
pub const MIN_PEER_VERSION: u32 = 1;

/// This build's release, sent in HELLO for error messages.
pub const RELEASE: &str = env!("CARGO_PKG_VERSION");

/// Capability bits in HELLO. A feature is used only when both sides offer it; a field added to
/// the end of a message is sent only under its capability (D5).
/// The capabilities this release offers.
pub const OFFER: u64 = caps::ZSTD | caps::FAST_CODEC;

pub mod caps {
    pub const ZSTD: u64 = 1 << 0;
    pub const FAST_CODEC: u64 = 1 << 1;
    pub const LANES: u64 = 1 << 2;
    pub const METADATA_CACHE: u64 = 1 << 3;
    pub const KEPT_OUTPUTS: u64 = 1 << 4;
}

/// Every capability bit: value, name, meaning.
pub const CAPABILITIES: &[(u64, &str, &str)] = &[
    (
        caps::ZSTD,
        "ZSTD",
        "zstd stream per lane and direction (D6)",
    ),
    (caps::FAST_CODEC, "FAST_CODEC", "the fast codec (D6)"),
    (caps::LANES, "LANES", "bulk lanes (D4)"),
    (
        caps::METADATA_CACHE,
        "METADATA_CACHE",
        "remote metadata cache (D11)",
    ),
    (caps::KEPT_OUTPUTS, "KEPT_OUTPUTS", "kept outputs (D25)"),
];

/// CPU feature bits in the remote HELLO (D20).
pub mod cpu {
    pub const AES: u32 = 1 << 0;
}

/// Every CPU feature bit: value, name, meaning.
pub const CPU_FEATURES: &[(u32, &str, &str)] =
    &[(cpu::AES, "AES", "AES instructions: AES-NI, ARMv8 AES (D20)")];

impl<'a> HelloHead<'a> {
    /// This build's offer.
    pub fn ours(capabilities: u64) -> HelloHead<'static> {
        HelloHead {
            version: PROTOCOL_VERSION,
            min_version: MIN_PEER_VERSION,
            release: RELEASE.as_bytes(),
            capabilities,
        }
    }

    /// Reads the head of a HELLO body of either direction, ignoring the rest.
    pub fn peek(body: &'a [u8]) -> Result<Self> {
        Self::decode(&mut Reader::new(body))
    }
}

/// What a session uses once both HELLOs are in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Agreed {
    /// The lower of the two versions.
    pub version: u32,
    /// Capabilities both sides offered.
    pub capabilities: u64,
}

impl Agreed {
    pub fn has(&self, cap: u64) -> bool {
        self.capabilities & cap == cap
    }
}

/// One side's versions, for [`VersionMismatch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Side {
    pub version: u32,
    pub min_version: u32,
    pub release: String,
}

impl From<&HelloHead<'_>> for Side {
    fn from(h: &HelloHead<'_>) -> Self {
        Side {
            version: h.version,
            min_version: h.min_version,
            release: String::from_utf8_lossy(h.release).into_owned(),
        }
    }
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "acola {} speaks protocol {} (accepts {}-{})",
            self.release, self.version, self.min_version, self.version
        )
    }
}

/// Both sides' versions, when they do not overlap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionMismatch {
    pub local: Side,
    pub remote: Side,
}

impl fmt::Display for VersionMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "incompatible protocol versions: local {}, remote {}; install the same release on \
             both sides (acola --install HOST)",
            self.local, self.remote
        )
    }
}

/// Settles the session's version and capabilities. Symmetric: both sides get the same result.
pub fn negotiate(local: &HelloHead<'_>, remote: &HelloHead<'_>) -> Result<Agreed> {
    if remote.version < local.min_version || local.version < remote.min_version {
        return Err(Error::IncompatibleVersion(Box::new(VersionMismatch {
            local: local.into(),
            remote: remote.into(),
        })));
    }
    Ok(Agreed {
        version: local.version.min(remote.version),
        capabilities: local.capabilities & remote.capabilities,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::{Attr, Kind, LocalHello, LocalMsg, RemoteHello, RemoteMsg};
    use crate::{Frame, Message, NodeRef};

    fn head(version: u32, min_version: u32, release: &[u8], caps: u64) -> HelloHead<'_> {
        HelloHead {
            version,
            min_version,
            release,
            capabilities: caps,
        }
    }

    fn remote_hello(head: HelloHead<'_>) -> RemoteHello<'_> {
        RemoteHello {
            head,
            system: b"Linux",
            arch: b"x86_64",
            cpu: cpu::AES,
            cache: None,
            staging_free: 1 << 30,
            lane_token: None,
        }
    }

    #[test]
    fn same_version_agrees_on_common_capabilities() {
        let local = HelloHead::ours(caps::ZSTD | caps::LANES);
        let remote = head(
            PROTOCOL_VERSION,
            1,
            b"0.1.0",
            caps::ZSTD | caps::FAST_CODEC | 1 << 40,
        );
        let agreed = negotiate(&local, &remote).unwrap();
        assert_eq!(
            agreed,
            Agreed {
                version: PROTOCOL_VERSION,
                capabilities: caps::ZSTD
            }
        );
        assert!(agreed.has(caps::ZSTD));
        assert!(!agreed.has(caps::LANES));
        assert_eq!(negotiate(&remote, &local).unwrap(), agreed);
    }

    #[test]
    fn overlapping_versions_use_the_lower() {
        let new = head(3, 1, b"0.3.0", 0);
        let old = head(2, 2, b"0.2.0", 0);
        assert_eq!(negotiate(&new, &old).unwrap().version, 2);
        assert_eq!(negotiate(&old, &new).unwrap().version, 2);
    }

    #[test]
    fn incompatible_versions_name_both() {
        // A newer agent with a HELLO layout this build cannot decode past its head.
        let mut body = Vec::new();
        remote_hello(head(9, 7, b"0.9.0", 0)).encode(&mut body);
        body.truncate(12);
        body.extend_from_slice(&[0xff; 4]);
        let mut frame = Vec::new();
        Frame {
            ty: 0x01,
            flags: 0,
            body: &body,
        }
        .encode(&mut frame)
        .unwrap();

        let (f, _) = Frame::split(&frame).unwrap().unwrap();
        assert!(
            RemoteMsg::decode_frame(f).is_err(),
            "the full HELLO does not decode"
        );
        let theirs = HelloHead::peek(f.body).unwrap();
        let text = negotiate(&HelloHead::ours(0), &theirs)
            .unwrap_err()
            .to_string();
        for want in [
            format!("local acola {RELEASE} speaks protocol {PROTOCOL_VERSION}"),
            "remote acola 0.9.0 speaks protocol 9 (accepts 7-9)".into(),
        ] {
            assert!(text.contains(&want), "{text:?} lacks {want:?}");
        }

        // And the other way round: an old agent below our minimum.
        let ours = head(5, 4, b"0.5.0", 0);
        let text = negotiate(&ours, &head(2, 1, b"0.2.0", 0))
            .unwrap_err()
            .to_string();
        assert!(
            text.contains("local acola 0.5.0 speaks protocol 5 (accepts 4-5)"),
            "{text}"
        );
        assert!(
            text.contains("remote acola 0.2.0 speaks protocol 2"),
            "{text}"
        );
    }

    #[test]
    fn peek_reads_both_directions() {
        let attr = Attr {
            kind: Kind::Dir,
            mode: 0o755,
            size: 0,
            mtime: 1,
            ctime: 2,
            nlink: 3,
            birth: None,
            target: b"",
        };
        let local = LocalHello {
            head: head(4, 2, b"x", caps::KEPT_OUTPUTS),
            session_token: [1; 32],
            tree_id: [2; 16],
            cache_key: [3; 32],
            root: NodeRef(7),
            root_attr: attr,
            journal: None,
        };
        let remote = remote_hello(head(5, 3, b"y", caps::LANES));
        let mut frames = Vec::new();
        LocalMsg::Hello(local.clone())
            .encode_frame(&mut frames)
            .unwrap();
        RemoteMsg::Hello(remote.clone())
            .encode_frame(&mut frames)
            .unwrap();
        let (f, n) = Frame::split(&frames).unwrap().unwrap();
        assert_eq!(HelloHead::peek(f.body).unwrap(), local.head);
        let (f, _) = Frame::split(&frames[n..]).unwrap().unwrap();
        assert_eq!(HelloHead::peek(f.body).unwrap(), remote.head);
    }
}
