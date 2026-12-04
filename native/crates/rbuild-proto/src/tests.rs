//! Property tests over every message of the table (task 2.1).

use std::collections::BTreeSet;

use arbitrary::{Arbitrary, Unstructured};

use crate::*;

/// xorshift64*: deterministic inputs for `Arbitrary`.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

const CASES: usize = 4000;

macro_rules! round_trips {
    ($msg:ident, $seed:expr) => {{
        let mut rng = Rng($seed);
        let mut seen = BTreeSet::new();
        for case in 0..CASES {
            let len = 1 + (rng.next() % 2048) as usize;
            let input = rng.bytes(len);
            let Ok(m) = $msg::arbitrary(&mut Unstructured::new(&input)) else {
                continue;
            };
            seen.insert(m.name());

            // Frame round trip.
            let mut buf = Vec::new();
            m.encode_frame(&mut buf).unwrap();
            assert_eq!(
                buf.len(),
                header_len(m.body_len()) + m.body_len(),
                "case {case}"
            );
            let (f, n) = Frame::split(&buf).unwrap().unwrap();
            assert_eq!((n, f.ty, f.flags), (buf.len(), m.ty(), 0));
            assert_eq!($msg::decode_frame(f), Ok(m.clone()), "case {case}");

            // The class is one the table lists.
            let info = $msg::MESSAGES.iter().find(|i| i.code == m.ty()).unwrap();
            assert_eq!(info.name, m.name());
            assert!(info.classes.contains(&m.priority()), "{}", m.name());

            // Unknown trailing bytes are ignored.
            let mut longer = f.body.to_vec();
            longer.extend_from_slice(&rng.bytes(1 + case % 17));
            assert_eq!($msg::decode(m.ty(), &longer), Ok(m.clone()), "case {case}");

            // Every cut inside the fields is an error, not a panic.
            let body = f.body;
            let step = (body.len() / 64).max(1);
            for cut in (0..body.len()).step_by(step) {
                assert!(
                    $msg::decode(m.ty(), &body[..cut]).is_err(),
                    "{} cut {cut}",
                    m.name()
                );
            }

            // A compressed frame is refused until the link decompresses it.
            let z = Frame {
                flags: flags::ZSTD,
                ..f
            };
            assert_eq!($msg::decode_frame(z), Err(Error::Compressed(flags::ZSTD)));
        }
        let all: BTreeSet<_> = $msg::MESSAGES.iter().map(|i| i.name).collect();
        assert_eq!(seen, all, "every message was generated");
    }};
}

#[test]
fn local_messages_round_trip() {
    round_trips!(LocalMsg, 0x9e37_79b9_7f4a_7c15);
}

#[test]
fn remote_messages_round_trip() {
    round_trips!(RemoteMsg, 0xc2b2_ae3d_27d4_eb4f);
}

#[test]
fn codes_and_names_unique() {
    for table in [LocalMsg::MESSAGES, RemoteMsg::MESSAGES] {
        let codes: BTreeSet<_> = table.iter().map(|m| m.code).collect();
        let names: BTreeSet<_> = table.iter().map(|m| m.name).collect();
        assert_eq!(codes.len(), table.len());
        assert_eq!(names.len(), table.len());
        for m in table {
            assert!(
                m.classes
                    .iter()
                    .all(|c| c.is_local_to_remote() == table[0].classes[0].is_local_to_remote())
            );
        }
    }
}

#[test]
fn design_messages_present() {
    // design.md "Messages", both tables.
    let local = "HELLO RUN SIGNAL CONNECT AUTH CACHE_DELTA DIR ENTRY ATTR DATA PLAN INVAL VALID \
                 APPLIED ERR ACK PING PONG BYE";
    let remote = "HELLO AUTH IO GETDIR LOOKUP GETATTR READ PROMOTE VALIDATE TOUCH HAVE DECLINE \
                  CREATE MKDIR SYMLINK LINK UNLINK RMDIR RENAME SETATTR CLOSE_WRITE WDATA EXIT \
                  ACK PING PONG BYE";
    for (names, table) in [(local, LocalMsg::MESSAGES), (remote, RemoteMsg::MESSAGES)] {
        let have: BTreeSet<_> = table.iter().map(|m| m.name).collect();
        let want: BTreeSet<_> = names.split_whitespace().collect();
        assert_eq!(have, want);
    }
}

#[test]
fn push_and_reply_classes() {
    let data = |req| {
        LocalMsg::Data(Data {
            req,
            node: NodeRef(1),
            version: 2,
            offset: 0,
            eof: true,
            raw: false,
            bytes: b"x",
        })
    };
    assert_eq!(data(Some(1)).priority(), Class::C2);
    assert_eq!(data(None).priority(), Class::C4);
    let dir = |req| {
        LocalMsg::Dir(Dir {
            req,
            dir: NodeRef(1),
            version: 2,
            page: 0,
            last: true,
            entries: vec![],
        })
    };
    assert_eq!(dir(Some(1)).priority(), Class::C1);
    assert_eq!(dir(None).priority(), Class::C3);
    assert_eq!(
        RemoteMsg::Touch(Touch { items: vec![] }).priority(),
        Class::U2
    );
}

#[test]
fn malformed_bodies_are_errors() {
    assert_eq!(
        LocalMsg::decode(0xee, &[]),
        Err(Error::UnknownType {
            direction: "local → remote",
            ty: 0xee
        })
    );
    // SIGNAL with an undefined signal number.
    assert_eq!(
        LocalMsg::decode(0x09, &[3]),
        Err(Error::InvalidValue {
            what: "SigNum",
            value: 3
        })
    );
    // IO with a bool-like option tag of 2 in GETDIR's `cached`.
    assert_eq!(
        RemoteMsg::decode(0x11, &[1, 1, 2]),
        Err(Error::InvalidValue {
            what: "option tag",
            value: 2
        })
    );
    // DIR with an entry count far above the bytes left.
    assert_eq!(
        LocalMsg::decode(0x10, &[0, 1, 1, 0, 1, 0xff, 0x7f]),
        Err(Error::Truncated)
    );
}

#[test]
fn names_borrow_from_the_buffer() {
    let mut buf = Vec::new();
    RemoteMsg::Lookup(Lookup {
        req: 1,
        dir: NodeRef(2),
        name: b"stdio.h",
    })
    .encode_frame(&mut buf)
    .unwrap();
    let (f, _) = Frame::split(&buf).unwrap().unwrap();
    let RemoteMsg::Lookup(l) = RemoteMsg::decode_frame(f).unwrap() else {
        panic!()
    };
    let range = buf.as_ptr_range();
    assert!(range.contains(&l.name.as_ptr()));
}

#[test]
fn fuzz_body_on_random_streams() {
    let mut rng = Rng(7);
    for _ in 0..20_000 {
        let len = (rng.next() % 256) as usize;
        fuzz::decode_stream(&rng.bytes(len));
    }
}
