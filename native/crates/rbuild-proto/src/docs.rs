//! `native/docs/protocol.md`, generated from the message table (task 2.4).

use std::fmt::Write;

use crate::hello::{self, caps, cpu};
use crate::messages::{ENUMS, LocalMsg, RECORDS, RemoteMsg};
use crate::{Class, MAX_FRAME};

pub struct EnumInfo {
    pub name: &'static str,
    pub doc: &'static str,
    pub values: &'static [(u8, &'static str, &'static str)],
}

pub struct RecordInfo {
    pub name: &'static str,
    pub doc: &'static str,
    pub fields: fn() -> Vec<FieldInfo>,
}

pub struct FieldInfo {
    pub name: &'static str,
    pub ty: String,
    pub doc: &'static str,
}

/// One row of a direction's message table.
pub struct MessageInfo {
    pub code: u8,
    pub name: &'static str,
    pub variant: &'static str,
    /// The body record's type as written in the table, e.g. `Dir < 'a >`.
    pub body: &'static str,
    pub classes: &'static [Class],
    pub doc: &'static str,
}

impl MessageInfo {
    pub fn body_record(&self) -> &'static str {
        self.body.split('<').next().unwrap_or(self.body).trim()
    }

    pub fn class_names(&self) -> String {
        let names: Vec<_> = self.classes.iter().map(|c| c.name()).collect();
        names.join(" or ")
    }
}

pub(crate) fn type_link(name: &str) -> String {
    format!("[`{name}`](#{})", name.to_lowercase())
}

/// Collapses a doc comment's lines into one paragraph.
fn text(doc: &str) -> String {
    doc.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn record(name: &str) -> &'static RecordInfo {
    RECORDS
        .iter()
        .find(|r| r.name == name)
        .expect("message body is a record")
}

fn field_table(out: &mut String, r: &RecordInfo) {
    let fields = (r.fields)();
    if fields.is_empty() {
        out.push_str("Empty body.\n\n");
        return;
    }
    out.push_str("| Field | Encoding | Notes |\n|---|---|---|\n");
    for f in fields {
        writeln!(out, "| `{}` | {} | {} |", f.name, f.ty, text(f.doc)).unwrap();
    }
    out.push('\n');
}

const INTRO: &str = "\
# rbuild wire protocol

Generated from the message table in `crates/rbuild-proto/src/messages.rs`; do not edit.
`cargo test -p rbuild-proto` fails when this file is stale, and
`RBUILD_BLESS=1 cargo test -p rbuild-proto` rewrites it. The reasons behind the format are in
`openspec/changes/native-protocol/design.md` (D5 framing, D7 priority classes).

## Frames

Each lane and direction is a stream of frames:

```
len varint | type u8 | flags u8 | body
```

- `len` counts the type, flags and body bytes, so it is at least 2. A `len` above
  MAX_FRAME bytes is an error as soon as it is read.
- `type` is the message code from the tables below; codes are per direction. An unknown code
  is an error.
- `flags` bits: `0x01` the body is a flush of the lane's zstd stream, `0x02` the body is
  compressed with the fast codec (D6). At most one of them; other bits are reserved and must be
  zero. Messages are decoded from uncompressed bodies only: the link decompresses first.
- `body` is the message's fields, in table order, with no tags or padding.

## Field encodings

- Unsigned integers are LEB128 varints (at most 10 bytes); a value too large for its field is an
  error.
- Signed integers are zigzag-encoded, then LEB128.
- `bool` is one byte, 0 or 1. Enums are one byte; values not listed are errors.
- Tokens, keys, nonces and hashes are fixed byte arrays with no length.
- Bytes and names are a varint length, then the bytes. Names are raw file-name bytes, not
  UTF-8. Decoders borrow them from the receive buffer.
- An optional value is one byte 0 (absent), or 1 followed by the value.
- A list is a varint count, then each element. A count above the bytes left is an error.
- NodeRef is a varint: the local file id, or a remote id with the top bit set (D3).
- Times are nanoseconds since the Unix epoch. Errno values are Linux's numbers.

Malformed input gives an error, never a panic; the decoder is fuzzed (`native/fuzz/`).

## Evolution

A message gains fields only at its end, each sent only under a capability both HELLOs offered.
A decoder ignores bytes after the fields it knows. Records inside lists never change. A new
message type is sent only under a capability.

";

/// The whole of `protocol.md`.
pub fn protocol_md() -> String {
    let mut out = INTRO.replace("MAX_FRAME", &format!("{MAX_FRAME} (16 MiB)"));

    out.push_str("## Versions and capabilities\n\n");
    out.push_str(
        "Both HELLOs start with `version`, `min_version`, `release` and `capabilities`; these \
         four never move, so a peer reads them before the rest of the body. Two peers are \
         compatible when each one's `version` is at least the other's `min_version`; the \
         session then speaks the lower `version` and uses the capabilities both offered. \
         Otherwise the session ends with an error naming both releases and versions.\n\n",
    );
    writeln!(
        out,
        "This build: protocol {}, accepting peers from {}.\n",
        hello::PROTOCOL_VERSION,
        hello::MIN_PEER_VERSION
    )
    .unwrap();
    out.push_str("| Capability bit | Name | Meaning |\n|---|---|---|\n");
    for (bit, name, what) in [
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
    ] {
        writeln!(out, "| `{bit:#x}` | {name} | {what} |").unwrap();
    }
    out.push_str("\n| CPU bit | Name | Meaning |\n|---|---|---|\n");
    writeln!(
        out,
        "| `{:#x}` | AES | AES instructions (D20) |\n",
        cpu::AES
    )
    .unwrap();

    out.push_str("## Priority classes\n\n");
    out.push_str(
        "Strictly ordered within a direction. Within a class: shortest remaining first, then \
         oldest, round-robin across files (D7). Bulk classes are paced by the bulk window and \
         may use extra lanes.\n\n| Class | Bulk | Messages | Purpose |\n|---|---|---|---|\n",
    );
    for &c in Class::ALL {
        let table = if c.is_local_to_remote() {
            LocalMsg::MESSAGES
        } else {
            RemoteMsg::MESSAGES
        };
        let names: Vec<_> = table
            .iter()
            .filter(|m| m.classes.contains(&c))
            .map(|m| m.name)
            .collect();
        let bulk = if c.is_bulk() { "yes" } else { "" };
        writeln!(
            out,
            "| {} | {bulk} | {} | {} |",
            c.name(),
            names.join(", "),
            c.description()
        )
        .unwrap();
    }
    out.push('\n');

    let mut bodies = Vec::new();
    for (title, table) in [
        (LocalMsg::DIRECTION, LocalMsg::MESSAGES),
        (RemoteMsg::DIRECTION, RemoteMsg::MESSAGES),
    ] {
        writeln!(out, "## Messages, {title}\n").unwrap();
        out.push_str("| Code | Message | Class | Body |\n|---|---|---|---|\n");
        for m in table {
            let body = m.body_record();
            writeln!(
                out,
                "| `{:#04x}` | {} | {} | `{body}` |",
                m.code,
                m.name,
                m.class_names()
            )
            .unwrap();
        }
        out.push('\n');
        for m in table {
            let r = record(m.body_record());
            bodies.push(r.name);
            writeln!(out, "### {:#04x} {}\n", m.code, m.name).unwrap();
            for doc in [r.doc, m.doc] {
                let t = text(doc);
                if !t.is_empty() {
                    writeln!(out, "{t}").unwrap();
                }
            }
            writeln!(out, "Class {}, body `{}`.\n", m.class_names(), r.name).unwrap();
            field_table(&mut out, r);
        }
    }

    out.push_str("## Records\n\nRecords appear inside messages, encoded field by field.\n\n");
    for r in RECORDS.iter().filter(|r| !bodies.contains(&r.name)) {
        writeln!(out, "### {}\n", r.name).unwrap();
        let t = text(r.doc);
        if !t.is_empty() {
            writeln!(out, "{t}\n").unwrap();
        }
        field_table(&mut out, r);
    }

    out.push_str("## Enums\n\nOne byte each.\n\n");
    for e in ENUMS {
        writeln!(out, "### {}\n", e.name).unwrap();
        let t = text(e.doc);
        if !t.is_empty() {
            writeln!(out, "{t}\n").unwrap();
        }
        out.push_str("| Value | Name | Notes |\n|---|---|---|\n");
        for (v, name, doc) in e.values {
            writeln!(out, "| {v} | {name} | {} |", text(doc)).unwrap();
        }
        out.push('\n');
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/protocol.md")
    }

    #[test]
    fn protocol_md_is_current() {
        let want = protocol_md();
        if std::env::var_os("RBUILD_BLESS").is_some() {
            std::fs::create_dir_all(path().parent().unwrap()).unwrap();
            std::fs::write(path(), &want).unwrap();
        }
        let have = std::fs::read_to_string(path()).unwrap_or_default();
        for table in [LocalMsg::MESSAGES, RemoteMsg::MESSAGES] {
            for m in table {
                let heading = format!("### {:#04x} {}\n", m.code, m.name);
                assert!(
                    have.contains(&heading),
                    "protocol.md lacks message {}",
                    m.name
                );
            }
        }
        assert!(
            have == want,
            "native/docs/protocol.md is stale; run RBUILD_BLESS=1 cargo test -p rbuild-proto"
        );
    }

    #[test]
    fn every_body_is_a_record() {
        for m in LocalMsg::MESSAGES.iter().chain(RemoteMsg::MESSAGES) {
            record(m.body_record());
        }
    }
}
