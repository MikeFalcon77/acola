//! Two-way compatibility (D5, task 2.5): three releases of one message table, as an older, a
//! middle and a newer peer would build it, exchange messages in both directions.

#![expect(dead_code, reason = "each generated release is used only in part")]

use crate::wire::{Reader, Wire, for_each_tagged, put_tagged, put_varint, tagged_len};
use crate::{Error, Message};

mod old {
    protocol! {
        enums {}
        records {
            Thing<'a> {
                a: u64,
                name: &'a [u8],
            }
        }
        messages Msg("test") {
            0x01 THING Thing(Thing<'a>) [C0] required;
        }
    }
}

/// Adds tag 1 to THING.
mod middle {
    protocol! {
        enums {}
        records {
            Thing<'a> {
                a: u64,
                name: &'a [u8];
                1 => b: u64,
            }
        }
        messages Msg("test") {
            0x01 THING Thing(Thing<'a>) [C0] required;
        }
    }
}

/// Adds tag 2 to THING, under a capability the middle release lacks, and a new message.
mod new {
    protocol! {
        enums {}
        records {
            Thing<'a> {
                a: u64,
                name: &'a [u8];
                1 => b: u64,
                2 => c: Vec<&'a [u8]>,
            }
            Other {
                x: u64,
            }
        }
        messages Msg("test") {
            0x01 THING Thing(Thing<'a>) [C0] required;
            0x02 OTHER Other(Other) [C0] optional;
        }
    }
}

fn body<'a, M: Message<'a>>(m: &M) -> Vec<u8> {
    let mut out = Vec::new();
    m.encode_body(&mut out);
    out
}

#[test]
fn newer_to_older() {
    let full = new::Msg::Thing(new::Thing {
        a: 7,
        name: b"n",
        b: Some(8),
        c: Some(vec![b"x", b"yz"]),
    });
    let bytes = body(&full);
    // A build from before tagged fields decoded the fixed fields and ignored the rest, as `Wire`
    // does for a record without tagged fields.
    let mut r = Reader::new(&bytes);
    assert_eq!(
        old::Thing::decode(&mut r),
        Ok(old::Thing { a: 7, name: b"n" })
    );
    // A build with tagged fields that knows none of these.
    assert_eq!(
        old::Msg::decode(0x01, &bytes),
        Ok(old::Msg::Thing(old::Thing { a: 7, name: b"n" }))
    );
    assert_eq!(
        middle::Msg::decode(0x01, &bytes),
        Ok(middle::Msg::Thing(middle::Thing {
            a: 7,
            name: b"n",
            b: Some(8)
        }))
    );

    // Only the later field set (the middle release lacks its capability, so the newer sends it
    // only to peers that agreed): no position for an older peer to misread.
    let later = new::Msg::Thing(new::Thing {
        a: 7,
        name: b"n",
        b: None,
        c: Some(vec![b"x"]),
    });
    assert_eq!(
        middle::Msg::decode(0x01, &body(&later)),
        Ok(middle::Msg::Thing(middle::Thing {
            a: 7,
            name: b"n",
            b: None
        }))
    );

    // A new message type is refused by an older peer, so it goes only to peers that agreed.
    let other = new::Msg::Other(new::Other { x: 1 });
    assert_eq!(
        old::Msg::decode(other.ty(), &body(&other)),
        Err(Error::UnknownType {
            direction: "test",
            ty: 0x02
        })
    );
}

#[test]
fn older_to_newer() {
    let m = old::Msg::Thing(old::Thing { a: 7, name: b"n" });
    let want = new::Msg::Thing(new::Thing {
        a: 7,
        name: b"n",
        b: None,
        c: None,
    });
    assert_eq!(new::Msg::decode(0x01, &body(&m)), Ok(want));

    let m = middle::Msg::Thing(middle::Thing {
        a: 7,
        name: b"n",
        b: Some(8),
    });
    let want = new::Msg::Thing(new::Thing {
        a: 7,
        name: b"n",
        b: Some(8),
        c: None,
    });
    assert_eq!(new::Msg::decode(0x01, &body(&m)), Ok(want));
}

#[test]
fn malformed_tagged_fields() {
    let fixed = body(&old::Msg::Thing(old::Thing { a: 7, name: b"n" }));
    let decode = |tail: &[u8]| {
        let mut b = fixed.clone();
        b.extend_from_slice(tail);
        new::Msg::decode(0x01, &b).map(|_| ())
    };
    let tagged = |fields: &[(u64, &[u8])]| {
        let mut out = Vec::new();
        for &(tag, value) in fields {
            put_varint(&mut out, tag);
            value.encode(&mut out);
        }
        out
    };

    assert_eq!(decode(&tagged(&[(1, &[8]), (9, b"skip me")])), Ok(()));
    assert_eq!(
        decode(&tagged(&[(0, &[])])),
        Err(Error::TagOrder { tag: 0, after: 0 })
    );
    assert_eq!(
        decode(&tagged(&[(9, &[]), (9, &[])])),
        Err(Error::TagOrder { tag: 9, after: 9 })
    );
    assert_eq!(
        decode(&tagged(&[(2, &[0]), (1, &[8])])),
        Err(Error::TagOrder { tag: 1, after: 2 })
    );
    // A known field with bytes left over, or cut short.
    assert_eq!(
        decode(&tagged(&[(1, &[8, 0])])),
        Err(Error::TaggedLength(1))
    );
    assert_eq!(decode(&tagged(&[(1, &[0x80])])), Err(Error::Truncated));
    // A length past the body's end.
    assert_eq!(decode(&[9, 5, 0]), Err(Error::Truncated));
    // An unknown field's value is never looked at.
    assert_eq!(decode(&tagged(&[(3, &[0xff; 4])])), Ok(()));
}

#[test]
fn tagged_field_encoding() {
    let mut out = Vec::new();
    put_tagged(&mut out, 300, &b"ab".as_slice());
    assert_eq!(out, [0xac, 0x02, 3, 2, b'a', b'b']);
    assert_eq!(out.len(), tagged_len(300, &b"ab".as_slice()));
    let mut seen = Vec::new();
    for_each_tagged(&mut Reader::new(&out), |tag, mut v| {
        seen.push((tag, v.take(3)?.to_vec()));
        Ok(())
    })
    .unwrap();
    assert_eq!(seen, [(300, vec![2, b'a', b'b'])]);
}

#[test]
fn tagged_fields_in_protocol_md() {
    let mut out = String::new();
    crate::docs::field_table(&mut out, new::RECORDS[0].fields);
    assert!(out.contains("| `name` | bytes |"), "{out}");
    assert!(out.contains("Tagged fields:"), "{out}");
    assert!(out.contains("| 2 | `c` | list of bytes |"), "{out}");
}

impl<'a> crate::hello::Outgoing<'a> for new::Msg<'a> {
    const PROTOCOL_1: crate::hello::Codes = crate::hello::Codes::of(&[0x01]);
}

/// A newer release's optional message: a peer that lacks it is accepted, and its list says so;
/// a peer that lacks a required one is refused.
#[test]
fn optional_and_required_messages() {
    use crate::HelloHead;
    use crate::hello::{Codes, check_peer};
    let head = HelloHead {
        version: 1,
        min_version: 1,
        release: b"0.1.0",
        capabilities: 0,
    };
    let old_peer = check_peer::<new::Msg>(&head, None).unwrap();
    assert!(old_peer.has(0x01) && !old_peer.has(0x02));
    let new_peer = check_peer::<new::Msg>(&head, Some(Codes::of(&[0x01, 0x02]).0)).unwrap();
    assert!(new_peer.has(0x02));
    let e = check_peer::<new::Msg>(&head, Some(Codes::of(&[0x02]).0)).unwrap_err();
    assert!(e.to_string().contains("required messages THING"), "{e}");
}
