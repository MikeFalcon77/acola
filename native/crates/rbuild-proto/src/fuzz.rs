//! The decoder fuzz target's body and helpers, shared by the property tests and `native/fuzz`
//! (libFuzzer and its stable harness).

use crate::{Frame, HelloHead, LocalMsg, Message, RemoteMsg};

/// xorshift64*: deterministic random input; any seed, 0 included.
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        if self.0 == 0 {
            // xorshift stays at 0 forever.
            self.0 = 0x9e37_79b9_7f4a_7c15;
        }
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// Uniform-ish in `0..n`; 0 when `n` is 0.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next_u64() as u8).collect()
    }
}

/// Checks that `m` encodes to a frame that decodes back to `m`, in a class its row lists.
/// `buf` is scratch space.
pub fn check_round_trip<'a, M: Message<'a>>(m: &M, buf: &mut Vec<u8>) {
    assert!(
        m.round_trips(buf),
        "{} does not round-trip: {m:?}",
        m.name()
    );
    assert_eq!(buf.len(), m.frame_len());
    assert!(m.info().classes.contains(&m.priority()), "{}", m.name());
}

/// Frames that decoded and frames that were refused.
#[derive(Debug, Default, Clone, Copy)]
pub struct Counts {
    pub ok: u64,
    pub refused: u64,
}

/// Decodes `data` as a stream of frames: the first byte picks the direction. Panics only when a
/// decoded message fails to round-trip; malformed input must give errors.
pub fn decode_stream(data: &[u8]) -> Counts {
    fn frames<'a, M: Message<'a>>(mut rest: &'a [u8]) -> Counts {
        let mut c = Counts::default();
        let mut buf = Vec::new();
        while let Ok(Some((frame, n))) = Frame::split(rest) {
            let _ = HelloHead::peek(frame.body);
            match M::decode_frame(frame) {
                Ok(m) => {
                    check_round_trip(&m, &mut buf);
                    c.ok += 1;
                }
                Err(_) => c.refused += 1,
            }
            rest = &rest[n..];
        }
        c
    }
    match data.split_first() {
        None => Counts::default(),
        Some((&dir, rest)) if dir & 1 == 0 => frames::<LocalMsg>(rest),
        Some((_, rest)) => frames::<RemoteMsg>(rest),
    }
}
