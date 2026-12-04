//! The macro behind the message table (`messages.rs`). From one table it generates the field
//! enums, the records, one enum of messages per direction with their codecs and priority
//! classes, `Arbitrary` for property tests and fuzzing, and the registries `protocol.md` is
//! generated from.

/// A message's priority class: a constant, or an expression over the message `m`.
macro_rules! class_of {
    ($m:ident; [$c:ident]) => {
        $crate::Class::$c
    };
    ($m:ident; [$($c:ident)+]; |$b:ident| $e:expr) => {{
        let $b = $m;
        $e
    }};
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
                }
            )*
        }
        $(
            $(#[doc = $dd:literal])*
            messages $dir:ident ($dirname:literal) {
                $(
                    $(#[doc = $md:literal])*
                    $code:literal $wire:ident $var:ident ($body:ty)
                        [$($cls:ident)|+] $(|$b:ident| $cexpr:expr)? ;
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
            }

            impl<'de $(, $rlt)?> $crate::wire::Wire<'de> for $rname $(<$rlt>)?
            where
                $( $fty: $crate::wire::Wire<'de>, )*
            {
                fn encode(&self, _out: &mut Vec<u8>) {
                    $( self.$fname.encode(_out); )*
                }
                fn encoded_len(&self) -> usize {
                    0 $( + self.$fname.encoded_len() )*
                }
                fn decode(_r: &mut $crate::wire::Reader<'de>) -> $crate::Result<Self> {
                    Ok($rname {
                        $( $fname: <$fty as $crate::wire::Wire<'de>>::decode(_r)?, )*
                    })
                }
            }

            impl $(<$rlt>)? $crate::wire::WireDoc for $rname $(<$rlt>)? {
                fn describe() -> String {
                    $crate::docs::type_link(stringify!($rname))
                }
            }

            impl $(<$rlt>)? $rname $(<$rlt>)? {
                fn doc_fields() -> Vec<$crate::docs::FieldInfo> {
                    vec![$(
                        $crate::docs::FieldInfo {
                            name: stringify!($fname),
                            ty: <$fty as $crate::wire::WireDoc>::describe(),
                            doc: concat!($($fd, "\n"),*),
                        },
                    )*]
                }
            }

            #[cfg(any(test, feature = "arbitrary"))]
            impl<'de $(, $rlt)?> arbitrary::Arbitrary<'de> for $rname $(<$rlt>)?
            where
                $( $fty: arbitrary::Arbitrary<'de>, )*
            {
                fn arbitrary(_u: &mut arbitrary::Unstructured<'de>) -> arbitrary::Result<Self> {
                    Ok($rname { $( $fname: _u.arbitrary()?, )* })
                }
            }
        )*

        pub(crate) const RECORDS: &[$crate::docs::RecordInfo] = &[$(
            $crate::docs::RecordInfo {
                name: stringify!($rname),
                doc: concat!($($rd, "\n"),*),
                fields: $rname::doc_fields,
            },
        )*];

        // ---- messages, one enum per direction ----
        $(
            $(#[doc = $dd])*
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub enum $dir<'a> {
                $( $(#[doc = $md])* $var($body), )*
            }

            impl<'a> $dir<'a> {
                /// Which way these messages travel.
                pub const DIRECTION: &'static str = $dirname;

                /// Every message of this direction, in table order.
                pub const MESSAGES: &'static [$crate::docs::MessageInfo] = &[$(
                    $crate::docs::MessageInfo {
                        code: $code,
                        name: stringify!($wire),
                        variant: stringify!($var),
                        body: stringify!($body),
                        classes: &[$($crate::Class::$cls),+],
                        doc: concat!($($md, "\n"),*),
                    },
                )*];

                /// The frame type code.
                pub fn ty(&self) -> u8 {
                    match self { $( Self::$var(_) => $code, )* }
                }

                /// The message's name in the protocol, e.g. `"DIR"`.
                pub fn name(&self) -> &'static str {
                    match self { $( Self::$var(_) => stringify!($wire), )* }
                }

                /// The priority class the sender queues this message in (D7).
                pub fn priority(&self) -> $crate::Class {
                    match self {
                        $( Self::$var(_m) => class_of!(_m; [$($cls)+] $(; |$b| $cexpr)?), )*
                    }
                }

                /// Bytes of the encoded body.
                pub fn body_len(&self) -> usize {
                    use $crate::wire::Wire;
                    match self { $( Self::$var(m) => m.encoded_len(), )* }
                }

                pub fn encode_body(&self, out: &mut Vec<u8>) {
                    use $crate::wire::Wire;
                    match self { $( Self::$var(m) => m.encode(out), )* }
                }

                /// Appends the whole frame, uncompressed.
                pub fn encode_frame(&self, out: &mut Vec<u8>) -> $crate::Result<()> {
                    $crate::frame::put_header(out, self.ty(), 0, self.body_len())?;
                    self.encode_body(out);
                    Ok(())
                }

                /// Decodes a body; bytes after the known fields are ignored (D5).
                pub fn decode(ty: u8, body: &'a [u8]) -> $crate::Result<Self> {
                    use $crate::wire::Wire;
                    let mut r = $crate::wire::Reader::new(body);
                    match ty {
                        $( $code => Ok(Self::$var(<$body>::decode(&mut r)?)), )*
                        _ => Err($crate::Error::UnknownType { direction: $dirname, ty }),
                    }
                }

                /// Decodes an uncompressed frame.
                pub fn decode_frame(frame: $crate::Frame<'a>) -> $crate::Result<Self> {
                    if frame.flags & $crate::flags::KNOWN != 0 {
                        return Err($crate::Error::Compressed(frame.flags));
                    }
                    Self::decode(frame.ty, frame.body)
                }
            }

            #[cfg(any(test, feature = "arbitrary"))]
            impl<'a> arbitrary::Arbitrary<'a> for $dir<'a> {
                fn arbitrary(u: &mut arbitrary::Unstructured<'a>) -> arbitrary::Result<Self> {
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
