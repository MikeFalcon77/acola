//! Version and capability negotiation in HELLO (D5, task 2.3).
//!
//! Both HELLOs start with the same four fields, which never move: `version`, `min_version`,
//! `release` and `capabilities`. A peer reads them with [`Offer::peek`] before decoding the rest,
//! so a peer whose HELLO has a different layout still gets an error naming both versions.

use std::fmt;

use crate::error::{Error, Result};
use crate::messages::{LocalHello, RemoteHello};
use crate::wire::{Reader, Wire};

/// Protocol version spoken by this build.
pub const PROTOCOL_VERSION: u32 = 1;

/// Oldest peer protocol version this build accepts.
pub const MIN_PEER_VERSION: u32 = 1;

/// This build's release, sent in HELLO for error messages.
pub const RELEASE: &str = env!("CARGO_PKG_VERSION");

/// Capability bits in HELLO. A feature is used only when both sides offer it; a field added to
/// the end of a message is sent only under its capability (D5).
pub mod caps {
    /// zstd stream per lane and direction (D6).
    pub const ZSTD: u64 = 1 << 0;
    /// The fast codec (D6).
    pub const FAST_CODEC: u64 = 1 << 1;
    /// Bulk lanes (D4).
    pub const LANES: u64 = 1 << 2;
    /// Remote metadata cache (D11).
    pub const METADATA_CACHE: u64 = 1 << 3;
    /// Kept outputs (D25).
    pub const KEPT_OUTPUTS: u64 = 1 << 4;
}

/// CPU feature bits in the remote HELLO (D20).
pub mod cpu {
    /// AES instructions (AES-NI, ARMv8 AES).
    pub const AES: u32 = 1 << 0;
}

/// What a peer offers: the fixed head of its HELLO.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer<'a> {
    pub version: u32,
    pub min_version: u32,
    pub release: &'a [u8],
    pub capabilities: u64,
}

impl<'a> Offer<'a> {
    /// This build's offer.
    pub fn ours(capabilities: u64) -> Offer<'static> {
        Offer {
            version: PROTOCOL_VERSION,
            min_version: MIN_PEER_VERSION,
            release: RELEASE.as_bytes(),
            capabilities,
        }
    }

    /// Reads the fixed head of a HELLO body of either direction, ignoring the rest.
    pub fn peek(body: &'a [u8]) -> Result<Self> {
        let mut r = Reader::new(body);
        Ok(Offer {
            version: u32::decode(&mut r)?,
            min_version: u32::decode(&mut r)?,
            release: <&[u8]>::decode(&mut r)?,
            capabilities: u64::decode(&mut r)?,
        })
    }
}

impl<'a> From<&LocalHello<'a>> for Offer<'a> {
    fn from(h: &LocalHello<'a>) -> Self {
        Offer {
            version: h.version,
            min_version: h.min_version,
            release: h.release,
            capabilities: h.capabilities,
        }
    }
}

impl<'a> From<&RemoteHello<'a>> for Offer<'a> {
    fn from(h: &RemoteHello<'a>) -> Self {
        Offer {
            version: h.version,
            min_version: h.min_version,
            release: h.release,
            capabilities: h.capabilities,
        }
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

/// Both sides' versions, when they do not overlap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionMismatch {
    pub local_version: u32,
    pub local_min: u32,
    pub local_release: String,
    pub remote_version: u32,
    pub remote_min: u32,
    pub remote_release: String,
}

impl fmt::Display for VersionMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "incompatible protocol versions: local rbuild {} speaks protocol {} (accepts {}-{}), \
             remote rbuild {} speaks protocol {} (accepts {}-{}); install the same release on \
             both sides (rbuild --install HOST)",
            self.local_release,
            self.local_version,
            self.local_min,
            self.local_version,
            self.remote_release,
            self.remote_version,
            self.remote_min,
            self.remote_version,
        )
    }
}

/// Settles the session's version and capabilities. Symmetric: both sides get the same result.
pub fn negotiate(local: &Offer<'_>, remote: &Offer<'_>) -> Result<Agreed> {
    if remote.version < local.min_version || local.version < remote.min_version {
        return Err(Error::IncompatibleVersion(Box::new(VersionMismatch {
            local_version: local.version,
            local_min: local.min_version,
            local_release: String::from_utf8_lossy(local.release).into_owned(),
            remote_version: remote.version,
            remote_min: remote.min_version,
            remote_release: String::from_utf8_lossy(remote.release).into_owned(),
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
    use crate::messages::{Attr, Kind, LocalMsg, RemoteMsg};
    use crate::{Frame, NodeRef};

    fn remote_hello(version: u32, min_version: u32, release: &[u8], caps: u64) -> RemoteHello<'_> {
        RemoteHello {
            version,
            min_version,
            release,
            capabilities: caps,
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
        let local = Offer::ours(caps::ZSTD | caps::LANES);
        let hello = remote_hello(
            PROTOCOL_VERSION,
            1,
            b"0.1.0",
            caps::ZSTD | caps::FAST_CODEC | 1 << 40,
        );
        let agreed = negotiate(&local, &Offer::from(&hello)).unwrap();
        assert_eq!(
            agreed,
            Agreed {
                version: PROTOCOL_VERSION,
                capabilities: caps::ZSTD
            }
        );
        assert!(agreed.has(caps::ZSTD));
        assert!(!agreed.has(caps::LANES));
        assert_eq!(negotiate(&Offer::from(&hello), &local).unwrap(), agreed);
    }

    #[test]
    fn overlapping_versions_use_the_lower() {
        let new = Offer {
            version: 3,
            min_version: 1,
            release: b"0.3.0",
            capabilities: 0,
        };
        let old = Offer {
            version: 2,
            min_version: 2,
            release: b"0.2.0",
            capabilities: 0,
        };
        assert_eq!(negotiate(&new, &old).unwrap().version, 2);
        assert_eq!(negotiate(&old, &new).unwrap().version, 2);
    }

    #[test]
    fn incompatible_versions_name_both() {
        // A newer agent with a HELLO layout this build cannot decode past its fixed head.
        let mut body = Vec::new();
        remote_hello(9, 7, b"0.9.0", 0).encode(&mut body);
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
        let theirs = Offer::peek(f.body).unwrap();
        let err = negotiate(&Offer::ours(0), &theirs).unwrap_err();
        let text = err.to_string();
        for want in [
            format!("local rbuild {RELEASE} speaks protocol {PROTOCOL_VERSION}"),
            "remote rbuild 0.9.0 speaks protocol 9 (accepts 7-9)".into(),
        ] {
            assert!(text.contains(&want), "{text:?} lacks {want:?}");
        }

        // And the other way round: an old agent below our minimum.
        let mut ours = Offer::ours(0);
        ours.version = 5;
        ours.min_version = 4;
        let old = remote_hello(2, 1, b"0.2.0", 0);
        let text = negotiate(&ours, &Offer::from(&old))
            .unwrap_err()
            .to_string();
        assert!(text.contains("speaks protocol 5 (accepts 4-5)"), "{text}");
        assert!(
            text.contains("remote rbuild 0.2.0 speaks protocol 2"),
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
        let hello = LocalHello {
            version: 4,
            min_version: 2,
            release: b"x",
            capabilities: caps::KEPT_OUTPUTS,
            session_token: [1; 32],
            tree_id: [2; 16],
            cache_key: [3; 32],
            root: NodeRef(7),
            root_attr: attr,
            journal: None,
        };
        let mut frame = Vec::new();
        LocalMsg::Hello(hello.clone())
            .encode_frame(&mut frame)
            .unwrap();
        let (f, _) = Frame::split(&frame).unwrap().unwrap();
        assert_eq!(Offer::peek(f.body).unwrap(), Offer::from(&hello));
    }
}
