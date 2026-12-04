//! The `decode` fuzz target on stable Rust: `cargo run --release --bin stable -- [SECONDS] [SEED]`.
//!
//! No coverage feedback: inputs are random bytes, and streams of valid frames (from `Arbitrary`
//! messages) with random mutations. A panicking input is written to `crashes/` and the run exits 1.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use arbitrary::{Arbitrary, Unstructured};
use rbuild_proto::{Frame, LocalMsg, RemoteMsg, fuzz};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

/// A stream of 1–8 valid frames of one direction, after the direction byte.
fn valid_stream(rng: &mut Rng) -> Vec<u8> {
    let dir = rng.next() as u8 & 1;
    let mut out = vec![dir];
    for _ in 0..1 + rng.below(8) {
        let n = 16 + rng.below(1024);
        let seed = rng.bytes(n);
        let mut u = Unstructured::new(&seed);
        if dir == 0 {
            if let Ok(m) = LocalMsg::arbitrary(&mut u) {
                m.encode_frame(&mut out).unwrap();
            }
        } else if let Ok(m) = RemoteMsg::arbitrary(&mut u) {
            m.encode_frame(&mut out).unwrap();
        }
    }
    out
}

fn mutate(rng: &mut Rng, data: &mut Vec<u8>) {
    const SPECIAL: [u8; 8] = [0x00, 0x01, 0x02, 0x7f, 0x80, 0xfe, 0xff, 0x03];
    for _ in 0..1 + rng.below(4) {
        if data.len() < 2 {
            data.extend(rng.bytes(4));
        }
        let at = 1 + rng.below(data.len() - 1);
        match rng.below(6) {
            0 => data[at] ^= 1 << rng.below(8),
            1 => data[at] = SPECIAL[rng.below(SPECIAL.len())],
            2 => data.truncate(at),
            3 => {
                let n = 1 + rng.below(16);
                let extra = rng.bytes(n);
                data.splice(at..at, extra);
            }
            4 => {
                let end = (at + 1 + rng.below(32)).min(data.len());
                data.drain(at..end);
            }
            _ => {
                let end = (at + 1 + rng.below(32)).min(data.len());
                let chunk = data[at..end].to_vec();
                let to = 1 + rng.below(data.len() - 1);
                data.splice(to..to, chunk);
            }
        }
    }
}

#[derive(Default)]
struct Counts {
    inputs: u64,
    frames_ok: u64,
    frames_err: u64,
}

fn count(data: &[u8], c: &mut Counts) {
    let Some((&dir, mut rest)) = data.split_first() else {
        return;
    };
    while let Ok(Some((f, n))) = Frame::split(rest) {
        let ok = if dir & 1 == 0 {
            LocalMsg::decode_frame(f).is_ok()
        } else {
            RemoteMsg::decode_frame(f).is_ok()
        };
        if ok {
            c.frames_ok += 1;
        } else {
            c.frames_err += 1;
        }
        rest = &rest[n..];
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let secs: u64 = args.next().map_or(600, |s| s.parse().expect("SECONDS"));
    let seed: u64 = args.next().map_or_else(
        || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos() as u64
                | 1
        },
        |s| s.parse().expect("SEED"),
    );
    eprintln!("stable fuzz of decode: {secs} s, seed {seed}");
    let mut rng = Rng(seed);
    let mut c = Counts::default();
    let start = Instant::now();
    let mut report = start;
    while start.elapsed() < Duration::from_secs(secs) {
        let mut data = match rng.below(4) {
            0 => {
                let n = rng.below(512);
                rng.bytes(n)
            }
            1 => valid_stream(&mut rng),
            _ => {
                let mut d = valid_stream(&mut rng);
                mutate(&mut rng, &mut d);
                d
            }
        };
        if data.is_empty() {
            data.push(0);
        }
        if catch_unwind(AssertUnwindSafe(|| fuzz::decode_stream(&data))).is_err() {
            std::fs::create_dir_all("crashes").unwrap();
            let path = format!("crashes/crash-{seed}-{}", c.inputs);
            std::fs::write(&path, &data).unwrap();
            eprintln!("panic on input {} (seed {seed}); saved to {path}", c.inputs);
            std::process::exit(1);
        }
        count(&data, &mut c);
        c.inputs += 1;
        if report.elapsed() >= Duration::from_secs(60) {
            report = Instant::now();
            eprintln!(
                "{:>4} s: {} inputs, {} frames decoded, {} refused",
                start.elapsed().as_secs(),
                c.inputs,
                c.frames_ok,
                c.frames_err
            );
        }
    }
    println!(
        "ok: {} s, seed {seed}, {} inputs, {} frames decoded, {} frames refused, no panic",
        start.elapsed().as_secs(),
        c.inputs,
        c.frames_ok,
        c.frames_err
    );
}
