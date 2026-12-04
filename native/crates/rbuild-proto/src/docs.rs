//! `native/docs/protocol.md`, generated from the message table (task 2.4).

use std::fmt::Write;

use crate::hello::{self, CAPABILITIES, CPU_FEATURES};
use crate::messages::{ENUMS, LocalMsg, RECORDS, RemoteMsg};
use crate::{Class, MAX_FRAME, Message, flags};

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
    /// The body record's name.
    pub body: &'static str,
    pub body_doc: &'static str,
    pub fields: fn() -> Vec<FieldInfo>,
    pub classes: &'static [Class],
    pub doc: &'static str,
}

impl MessageInfo {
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

/// Writes a doc comment as a paragraph, if there is one.
fn para(out: &mut String, doc: &str) {
    let t = text(doc);
    if !t.is_empty() {
        let _ = writeln!(out, "{t}\n");
    }
}

fn field_table(out: &mut String, fields: fn() -> Vec<FieldInfo>) {
    let fields = fields();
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

macro_rules! INTRO {
    () => {
        "\
# rbuild wire protocol

Generated from the message table in `crates/rbuild-proto/src/messages.rs`; do not edit.
`cargo test -p rbuild-proto` fails when this file is stale, and
`RBUILD_BLESS=1 cargo test -p rbuild-proto` rewrites it (and fails once, to say so). The reasons behind the format are in
`openspec/changes/native-protocol/design.md` (D5 framing, D7 priority classes).

## Frames

Each lane and direction is a stream of frames:

```text
len varint | type u8 | flags u8 | body
```

- `len` counts the type, flags and body bytes, so it is at least 2. A `len` above
  {max_frame} bytes ({max_mib} MiB) is an error as soon as it is read.
- `type` is the message code from the tables below; codes are per direction. An unknown code
  is an error.
- `flags` bits: `{zstd:#04x}` the body is a flush of the lane's zstd stream, `{fast:#04x}` the body is
  compressed with the fast codec (D6). At most one of them; other bits are reserved and must be
  zero. Messages are decoded from uncompressed bodies only: the link decompresses first, and a
  decompressed body above {max_frame} bytes is an error too.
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

"
    };
}

/// The whole of `protocol.md`.
pub fn protocol_md() -> String {
    let mut out = format!(
        INTRO!(),
        max_frame = MAX_FRAME,
        max_mib = MAX_FRAME >> 20,
        zstd = flags::ZSTD,
        fast = flags::FAST,
    );

    out.push_str("## Versions and capabilities\n\n");
    out.push_str(
        "Both HELLOs start with `HelloHead` (`version`, `min_version`, `release`, `capabilities`), \
         whose layout never changes, so a peer reads it before the rest of the body. Two peers are \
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
    for (bit, name, what) in CAPABILITIES {
        let _ = writeln!(out, "| `{bit:#x}` | {name} | {what} |");
    }
    out.push_str("\n| CPU bit | Name | Meaning |\n|---|---|---|\n");
    for (bit, name, what) in CPU_FEATURES {
        let _ = writeln!(out, "| `{bit:#x}` | {name} | {what} |");
    }
    out.push('\n');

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
            let _ = writeln!(
                out,
                "| `{:#04x}` | {} | {} | `{}` |",
                m.code,
                m.name,
                m.class_names(),
                m.body
            );
        }
        out.push('\n');
        for m in table {
            bodies.push(m.body);
            let _ = writeln!(out, "### {:#04x} {}\n", m.code, m.name);
            para(&mut out, &format!("{} {}", m.body_doc, m.doc));
            let _ = writeln!(out, "Class {}, body `{}`.\n", m.class_names(), m.body);
            field_table(&mut out, m.fields);
        }
    }

    out.push_str("## Records\n\nRecords appear inside messages, encoded field by field.\n\n");
    for r in RECORDS.iter().filter(|r| !bodies.contains(&r.name)) {
        let _ = writeln!(out, "### {}\n", r.name);
        para(&mut out, r.doc);
        field_table(&mut out, r.fields);
    }

    out.push_str("## Enums\n\nOne byte each.\n\n");
    for e in ENUMS {
        let _ = writeln!(out, "### {}\n", e.name);
        para(&mut out, e.doc);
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
        let have = std::fs::read_to_string(path()).unwrap_or_default();
        if std::env::var_os("RBUILD_BLESS").is_some() && have != want {
            std::fs::create_dir_all(path().parent().unwrap()).unwrap();
            std::fs::write(path(), &want).unwrap();
            panic!("rewrote native/docs/protocol.md; rerun without RBUILD_BLESS");
        }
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
}
