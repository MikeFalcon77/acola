//! The macro behind the message table (`messages.rs`). From one table it generates the field
//! enums, the records, one enum of messages per direction with their codecs and priority
//! classes, `Arbitrary` for property tests and fuzzing, and the registries `protocol.md` is
//! generated from.
//!
//! A message row ends with `required` (every peer must decode it, checked at HELLO) or
//! `optional` (sent only to a peer that lists it).
//!
//! A record lists its fixed fields, then optionally `;` and its tagged fields as
//! `TAG => name: Type`, each an `Option<Type>` in the struct. Tagged fields are encoded only at
//! the end of a message body, so only message bodies have them.

/// A message's priority class: one class, or `reply | push` chosen by whether `req` is set.
macro_rules! class_of {
    ($m:ident; $c:ident) => {
        $crate::Class::$c
    };
    ($m:ident; $reply:ident | $push:ident) => {
        if $m.req.is_some() {
            $crate::Class::$reply
        } else {
            $crate::Class::$push
        }
    };
}

/// A row's `required` or `optional`: whether every peer must decode the message (D5).
macro_rules! need {
    (required) => {
        true
    };
    (optional) => {
        false
    };
}

/// `Wire` for a record without tagged fields, so it can be a field of another record.
macro_rules! record_wire {
    ([] $rname:ident $(<$rlt:lifetime>)? { $( $fname:ident : $fty:ty ),* }) => {
        impl<'de $(, $rlt)?> $crate::wire::Wire<'de> for $rname $(<$rlt>)?
        where
            $( $fty: $crate::wire::Wire<'de>, )*
        {
            fn encode(&self, out: &mut Vec<u8>) {
                $crate::wire::Body::encode_body(self, out)
            }
            fn encoded_len(&self) -> usize {
                $crate::wire::Body::body_len(self)
            }
            fn decode(_r: &mut $crate::wire::Reader<'de>) -> $crate::Result<Self> {
                Ok($rname { $( $fname: <$fty as $crate::wire::Wire<'de>>::decode(_r)?, )* })
            }
        }
    };
    ([$($tag:tt)+] $($rest:tt)*) => {};
}

macro_rules! protocol {
    (
        enums {
            $(
                $(#[doc = $ed:literal])*
                $ename:ident {
                    $( $(#[doc = $vd:literal])* $vname:ident = $vval:literal ),* $(,)?
                }
            )*
        }
        records {
            $(
                $(#[doc = $rd:literal])*
                $rname:ident $(<$rlt:lifetime>)? {
                    $( $(#[doc = $fd:literal])* $fname:ident : $fty:ty ),* $(,)?
                    $( ;
                        $( $(#[doc = $td:literal])* $tag:literal => $tname:ident : $tty:ty ),*
                        $(,)?
                    )?
                }
            )*
        }
        $(
            $(#[doc = $dd:literal])*
            messages $dir:ident ($dirname:literal) {
                $(
                    $(#[doc = $md:literal])*
                    $code:literal $wire:ident $var:ident ($body:ident $(<$blt:lifetime>)?)
                        [$cls:ident $(| $push:ident)?] $need:ident ;
                )*
            }
        )*
    ) => {
        // ---- field enums ----
        $(
            $(#[doc = $ed])*
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
            #[repr(u8)]
            pub enum $ename {
                $( $(#[doc = $vd])* $vname = $vval, )*
            }

            impl $ename {
                pub const ALL: &'static [$ename] = &[$($ename::$vname),*];
            }

            impl $crate::wire::Wire<'_> for $ename {
                fn encode(&self, out: &mut Vec<u8>) {
                    out.push(*self as u8);
                }
                fn encoded_len(&self) -> usize {
                    1
                }
                fn decode(r: &mut $crate::wire::Reader<'_>) -> $crate::Result<Self> {
                    match r.byte()? {
                        $( $vval => Ok($ename::$vname), )*
                        v => Err($crate::Error::InvalidValue {
                            what: stringify!($ename),
                            value: v.into(),
                        }),
                    }
                }
            }

            impl $crate::wire::WireDoc for $ename {
                fn describe() -> String {
                    $crate::docs::type_link(stringify!($ename))
                }
            }

            #[cfg(any(test, feature = "arbitrary"))]
            impl<'de> arbitrary::Arbitrary<'de> for $ename {
                fn arbitrary(u: &mut arbitrary::Unstructured<'de>) -> arbitrary::Result<Self> {
                    u.choose(Self::ALL).copied()
                }
            }
        )*

        pub(crate) const ENUMS: &[$crate::docs::EnumInfo] = &[$(
            $crate::docs::EnumInfo {
                name: stringify!($ename),
                doc: concat!($($ed, "\n"),*),
                values: &[$( ($vval, stringify!($vname), concat!($($vd, "\n"),*)) ),*],
            },
        )*];

        // ---- records ----
        $(
            $(#[doc = $rd])*
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct $rname $(<$rlt>)? {
                $( $(#[doc = $fd])* pub $fname: $fty, )*
                $( $( $(#[doc = $td])* pub $tname: Option<$tty>, )* )?
            }

            const _: () = {
                // Tags rise strictly from 1: the encoder writes them in this order.
                let tags: &[u64] = &[$( $($tag),* )?];
                let mut i = 0;
                while i < tags.len() {
                    assert!(tags[i] >= 1 && (i == 0 || tags[i - 1] < tags[i]));
                    i += 1;
                }
            };

            impl<'de $(, $rlt)?> $crate::wire::Body<'de> for $rname $(<$rlt>)?
            where
                $( $fty: $crate::wire::Wire<'de>, )*
                $( $( $tty: $crate::wire::Wire<'de>, )* )?
            {
                fn body_len(&self) -> usize {
                    0 $( + $crate::wire::Wire::encoded_len(&self.$fname) )*
                    $( $(
                        + self.$tname.as_ref().map_or(0, |v| $crate::wire::tagged_len($tag, v))
                    )* )?
                }
                fn encode_body(&self, _out: &mut Vec<u8>) {
                    $( $crate::wire::Wire::encode(&self.$fname, _out); )*
                    $( $(
                        if let Some(v) = &self.$tname {
                            $crate::wire::put_tagged(_out, $tag, v);
                        }
                    )* )?
                }
                fn decode_body(r: &mut $crate::wire::Reader<'de>) -> $crate::Result<Self> {
                    #[allow(unused_mut, reason = "records without tagged fields never reassign `m`")]
                    let mut m = $rname {
                        $( $fname: <$fty as $crate::wire::Wire<'de>>::decode(r)?, )*
                        $( $( $tname: None, )* )?
                    };
                    $crate::wire::for_each_tagged(r, |_tag, _value| {
                        $( $(
                            if _tag == $tag {
                                m.$tname = Some($crate::wire::tagged_value(_tag, _value)?);
                            } else
                        )* )?
                        {}
                        Ok(())
                    })?;
                    Ok(m)
                }
            }

            // Only a record without tagged fields is a field of others: tagged fields run to
            // the end of a body.
            record_wire!([$( $($tag)* )?] $rname $(<$rlt>)? { $( $fname: $fty ),* });

            impl $(<$rlt>)? $crate::wire::WireDoc for $rname $(<$rlt>)? {
                fn describe() -> String {
                    $crate::docs::type_link(stringify!($rname))
                }
            }

            impl $(<$rlt>)? $rname $(<$rlt>)? {
                const DOC: &'static str = concat!($($rd, "\n"),*);

                fn doc_fields() -> Vec<$crate::docs::FieldInfo> {
                    vec![
                        $( $crate::docs::FieldInfo {
                            tag: None,
                            name: stringify!($fname),
                            ty: <$fty as $crate::wire::WireDoc>::describe(),
                            doc: concat!($($fd, "\n"),*),
                        }, )*
                        $( $( $crate::docs::FieldInfo {
                            tag: Some($tag),
                            name: stringify!($tname),
                            ty: <$tty as $crate::wire::WireDoc>::describe(),
                            doc: concat!($($td, "\n"),*),
                        }, )* )?
                    ]
                }
            }

            #[cfg(any(test, feature = "arbitrary"))]
            impl<'de $(, $rlt)?> arbitrary::Arbitrary<'de> for $rname $(<$rlt>)?
            where
                $( $fty: arbitrary::Arbitrary<'de>, )*
                $( $( $tty: arbitrary::Arbitrary<'de>, )* )?
            {
                fn arbitrary(_u: &mut arbitrary::Unstructured<'de>) -> arbitrary::Result<Self> {
                    Ok($rname {
                        $( $fname: _u.arbitrary()?, )*
                        $( $( $tname: _u.arbitrary()?, )* )?
                    })
                }
            }
        )*

        pub(crate) const RECORDS: &[$crate::docs::RecordInfo] = &[$(
            $crate::docs::RecordInfo {
                name: stringify!($rname),
                doc: $rname::DOC,
                fields: $rname::doc_fields,
            },
        )*];

        // ---- messages, one enum per direction ----
        $(
            $(#[doc = $dd])*
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub enum $dir<'a> {
                $( $(#[doc = $md])* $var($body $(<$blt>)?), )*
            }

            impl<'a> $crate::Message<'a> for $dir<'a> {
                const DIRECTION: &'static str = $dirname;

                const MESSAGES: &'static [$crate::docs::MessageInfo] = &[$(
                    $crate::docs::MessageInfo {
                        code: $code,
                        name: stringify!($wire),
                        body: stringify!($body),
                        body_doc: $body::DOC,
                        fields: $body::doc_fields,
                        classes: &[$crate::Class::$cls $(, $crate::Class::$push)?],
                        required: need!($need),
                        doc: concat!($($md, "\n"),*),
                    },
                )*];

                fn info(&self) -> &'static $crate::docs::MessageInfo {
                    enum Ix { $($var),* }
                    let i = match self { $( Self::$var(_) => Ix::$var as usize, )* };
                    &Self::MESSAGES[i]
                }

                fn priority(&self) -> $crate::Class {
                    match self {
                        $( Self::$var(_m) => class_of!(_m; $cls $(| $push)?), )*
                    }
                }

                fn body_len(&self) -> usize {
                    use $crate::wire::Body;
                    match self { $( Self::$var(m) => m.body_len(), )* }
                }

                fn encode_body(&self, out: &mut Vec<u8>) {
                    use $crate::wire::Body;
                    match self { $( Self::$var(m) => m.encode_body(out), )* }
                }

                #[cfg(any(test, feature = "arbitrary"))]
                fn round_trips(&self, buf: &mut Vec<u8>) -> bool {
                    buf.clear();
                    if self.encode_frame(buf).is_err() {
                        return false;
                    }
                    match $crate::Frame::split(buf) {
                        Ok(Some((f, n))) if n == buf.len() && f.ty == self.ty() => {
                            $dir::decode_frame(f).is_ok_and(|m| &m == self)
                        }
                        _ => false,
                    }
                }

                fn decode(ty: u8, body: &'a [u8]) -> $crate::Result<Self> {
                    use $crate::wire::Body;
                    let mut r = $crate::wire::Reader::new(body);
                    match ty {
                        $( $code => Ok(Self::$var(<$body $(<$blt>)?>::decode_body(&mut r)?)), )*
                        _ => Err($crate::Error::UnknownType { direction: $dirname, ty }),
                    }
                }
            }

            #[cfg(any(test, feature = "arbitrary"))]
            impl<'a> arbitrary::Arbitrary<'a> for $dir<'a> {
                fn arbitrary(u: &mut arbitrary::Unstructured<'a>) -> arbitrary::Result<Self> {
                    use $crate::Message;
                    let mut _i = u.choose_index(Self::MESSAGES.len())?;
                    $(
                        if _i == 0 {
                            return Ok(Self::$var(u.arbitrary()?));
                        }
                        _i -= 1;
                    )*
                    unreachable!()
                }
            }
        )*
    };
}
