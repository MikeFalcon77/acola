//! Compression (D6): a zstd stream per lane and direction, LZ4 per frame, raw bypass, and the
//! per-frame rule with speeds measured during the session.

use std::time::Instant;

use acola_proto::flags;
use acola_proto::{MAX_FRAME, wire::Reader, wire::put_varint};
use zstd::stream::raw::{
    CParameter, DParameter, Decoder as ZDec, Encoder as ZEnc, InBuffer, Operation, OutBuffer,
};

use crate::{Error, Result};

/// Smaller bodies are never compressed: the codecs' overhead eats the gain.
pub const MIN_COMPRESS: usize = 64;
/// Bodies above this are probed with LZ4 on their first 4 KiB first (D6).
const PROBE: usize = 4096;
/// A probe that saves less than this share sends the body raw.
const PROBE_MIN_SAVING: f64 = 0.05;
/// While the rule sends everything raw, every this many frames go through LZ4 anyway, so the
/// estimates follow the machine.
const PROBE_EVERY: u32 = 64;
/// zstd's window: 8 MiB (D6).
const WINDOW_LOG: u32 = 23;
/// Weight of a new measurement in the running estimates.
const EWMA: f64 = 0.125;
/// Measured speeds count only from frames this large; smaller ones are timer noise.
const TIMED_MIN: usize = 4096;

/// zstd levels the encoder chooses from.
pub const LEVELS: [i32; 3] = [1, 3, 6];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Codec {
    Zstd,
    Lz4,
}

impl Codec {
    pub fn flag(self) -> u8 {
        match self {
            Codec::Zstd => flags::ZSTD,
            Codec::Lz4 => flags::FAST,
        }
    }

    /// The codec of a frame with `flags`; none when it is not compressed.
    pub fn from_flags(f: u8) -> Option<Codec> {
        if f & flags::ZSTD != 0 {
            Some(Codec::Zstd)
        } else if f & flags::FAST != 0 {
            Some(Codec::Lz4)
        } else {
            None
        }
    }
}

/// Ratio and speeds of one codec setting, in bytes of uncompressed data per second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speed {
    pub ratio: f64,
    pub compress: f64,
    pub decompress: f64,
}

impl Speed {
    /// Seconds per uncompressed byte to compress, send at `link` bytes/s, and decompress (D6).
    fn cost(&self, link: f64) -> f64 {
        1.0 / self.compress + 1.0 / self.decompress + 1.0 / (self.ratio * link)
    }
}

/// Starting values (design.md D6, task 3.2: source files in 23 KiB frames on a many-core build
/// host); the session replaces them with its own measurements.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Start {
    pub lz4: Speed,
    /// One per entry of [`LEVELS`].
    pub zstd: [Speed; 3],
}

impl Default for Start {
    fn default() -> Start {
        let s = |ratio, c: f64, d: f64| Speed {
            ratio,
            compress: c * 1e6,
            decompress: d * 1e6,
        };
        Start {
            lz4: s(2.9, 470.0, 2200.0),
            zstd: [
                s(5.4, 300.0, 1000.0),
                s(6.3, 250.0, 950.0),
                s(7.2, 100.0, 1050.0),
            ],
        }
    }
}

/// Codec settings of one lane direction.
#[derive(Debug, Clone, Copy)]
pub struct Config {
    /// Codecs both sides offered (HELLO).
    pub zstd: bool,
    pub lz4: bool,
    pub start: Start,
    /// Time compression and update the estimates; off in the simulator, which keeps them fixed.
    pub measure: bool,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            zstd: true,
            lz4: true,
            start: Start::default(),
            measure: true,
        }
    }
}

/// The sender's view of the codecs: running estimates and what it chose.
#[derive(Debug, Clone)]
struct Estimates {
    lz4: Speed,
    /// Measured over started values, for compress speed and ratio: one factor for all levels.
    zstd_speed: f64,
    zstd_ratio: f64,
    zstd_decompress: f64,
}

impl Estimates {
    fn zstd(&self, start: &Start, i: usize) -> Speed {
        let s = start.zstd[i];
        Speed {
            ratio: (s.ratio * self.zstd_ratio).max(1.0),
            compress: s.compress * self.zstd_speed,
            decompress: self.zstd_decompress,
        }
    }
}

fn ewma(old: f64, new: f64) -> f64 {
    old + EWMA * (new - old)
}

/// What [`Encoder::encode`] did with a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Encoded {
    pub codec: Option<Codec>,
    /// Bytes of the frame on the wire.
    pub wire: usize,
}

/// Compresses one lane direction's frames.
pub struct Encoder {
    cfg: Config,
    est: Estimates,
    zstd: Option<ZEnc<'static>>,
    level: usize,
    raw_run: u32,
    scratch: Vec<u8>,
}

impl Encoder {
    pub fn new(cfg: Config) -> Result<Encoder> {
        let zstd = if cfg.zstd {
            let mut e = ZEnc::new(LEVELS[1]).map_err(Error::codec)?;
            e.set_parameter(CParameter::WindowLog(WINDOW_LOG))
                .map_err(Error::codec)?;
            Some(e)
        } else {
            None
        };
        Ok(Encoder {
            est: Estimates {
                lz4: cfg.start.lz4,
                zstd_speed: 1.0,
                zstd_ratio: 1.0,
                zstd_decompress: cfg.start.zstd[1].decompress,
            },
            cfg,
            zstd,
            level: 1,
            raw_run: 0,
            scratch: Vec::new(),
        })
    }

    /// The decompression rate the peer reported in ACK for frames of `codec` (D6).
    pub fn peer_decompress(&mut self, codec: Codec, rate: u64) {
        if !self.cfg.measure || rate == 0 {
            return;
        }
        let r = rate as f64;
        match codec {
            Codec::Lz4 => self.est.lz4.decompress = ewma(self.est.lz4.decompress, r),
            Codec::Zstd => self.est.zstd_decompress = ewma(self.est.zstd_decompress, r),
        }
    }

    /// The codec and zstd level that deliver a body fastest over a link of `link` bytes/s, or
    /// none when raw is fastest: compress when 1/Cs + 1/Ds < (1 − 1/r) / B (D6).
    pub fn choose(&self, link: f64) -> Option<(Codec, usize)> {
        let mut best: Option<(Codec, usize)> = None;
        let mut cost = 1.0 / link;
        if self.cfg.lz4 && self.est.lz4.cost(link) < cost {
            cost = self.est.lz4.cost(link);
            best = Some((Codec::Lz4, 0));
        }
        if self.cfg.zstd {
            for i in 0..LEVELS.len() {
                let c = self.est.zstd(&self.cfg.start, i).cost(link);
                if c < cost {
                    cost = c;
                    best = Some((Codec::Zstd, i));
                }
            }
        }
        best
    }

    /// Appends the frame of `body` to `out`, compressed when the rule says so for a link of
    /// `link` bytes/s.
    pub fn encode(
        &mut self,
        ty: u8,
        body: &[u8],
        raw: bool,
        link: f64,
        out: &mut Vec<u8>,
    ) -> Result<Encoded> {
        let start = out.len();
        let codec = if raw || body.len() < MIN_COMPRESS {
            None
        } else {
            self.pick(body, link)
        };
        match codec {
            None => {
                acola_proto::put_header(out, ty, 0, body.len())?;
                out.extend_from_slice(body);
            }
            Some((codec, level)) => {
                let timer = (self.cfg.measure && body.len() >= TIMED_MIN).then(Instant::now);
                let mut scratch = std::mem::take(&mut self.scratch);
                scratch.clear();
                match codec {
                    Codec::Lz4 => lz4_compress(body, &mut scratch),
                    Codec::Zstd => self.zstd_compress(level, body, &mut scratch)?,
                }
                if let Some(t) = timer {
                    let speed = body.len() as f64 / t.elapsed().as_secs_f64().max(1e-9);
                    self.learn(codec, level, body.len(), scratch.len(), speed);
                } else if self.cfg.measure {
                    self.learn_ratio(codec, level, body.len(), scratch.len());
                }
                if codec == Codec::Lz4 && scratch.len() >= body.len() {
                    // LZ4 frames stand alone, so a body it did not shrink can go raw instead.
                    acola_proto::put_header(out, ty, 0, body.len())?;
                    out.extend_from_slice(body);
                    self.scratch = scratch;
                    return Ok(Encoded {
                        codec: None,
                        wire: out.len() - start,
                    });
                }
                acola_proto::put_header(out, ty, codec.flag(), scratch.len())?;
                out.extend_from_slice(&scratch);
                self.scratch = scratch;
            }
        }
        Ok(Encoded {
            codec: codec.map(|c| c.0),
            wire: out.len() - start,
        })
    }

    fn pick(&mut self, body: &[u8], link: f64) -> Option<(Codec, usize)> {
        let choice = match self.choose(link) {
            Some(c) => Some(c),
            None if self.cfg.lz4 && self.raw_run >= PROBE_EVERY => Some((Codec::Lz4, 0)),
            None => {
                self.raw_run += 1;
                return None;
            }
        };
        self.raw_run = 0;
        if body.len() > PROBE && !compresses(&body[..PROBE], &mut self.scratch) {
            return None;
        }
        choice
    }

    fn zstd_compress(&mut self, level: usize, body: &[u8], out: &mut Vec<u8>) -> Result<()> {
        let z = self.zstd.as_mut().expect("zstd offered");
        if level != self.level {
            z.set_parameter(CParameter::CompressionLevel(LEVELS[level]))
                .map_err(Error::codec)?;
            self.level = level;
        }
        out.reserve(zstd::zstd_safe::compress_bound(body.len()) + 64);
        let mut input = InBuffer::around(body);
        while input.pos() < body.len() {
            let mut o = OutBuffer::around_pos(out, out.len());
            z.run(&mut input, &mut o).map_err(Error::codec)?;
            if out.capacity() - out.len() < 4096 {
                out.reserve(64 << 10);
            }
        }
        loop {
            let mut o = OutBuffer::around_pos(out, out.len());
            if z.flush(&mut o).map_err(Error::codec)? == 0 {
                return Ok(());
            }
            out.reserve(64 << 10);
        }
    }

    fn learn(&mut self, codec: Codec, level: usize, n: usize, m: usize, speed: f64) {
        self.learn_ratio(codec, level, n, m);
        match codec {
            Codec::Lz4 => self.est.lz4.compress = ewma(self.est.lz4.compress, speed),
            Codec::Zstd => {
                let f = speed / self.cfg.start.zstd[level].compress;
                self.est.zstd_speed = ewma(self.est.zstd_speed, f);
            }
        }
    }

    fn learn_ratio(&mut self, codec: Codec, level: usize, n: usize, m: usize) {
        let r = n as f64 / m.max(1) as f64;
        match codec {
            Codec::Lz4 => self.est.lz4.ratio = ewma(self.est.lz4.ratio, r),
            Codec::Zstd => {
                let f = r / self.cfg.start.zstd[level].ratio;
                self.est.zstd_ratio = ewma(self.est.zstd_ratio, f);
            }
        }
    }

    #[cfg(test)]
    fn estimates(&self) -> (Speed, Speed) {
        (self.est.lz4, self.est.zstd(&self.cfg.start, self.level))
    }
}

/// An LZ4 body: the uncompressed length, then one block.
fn lz4_compress(body: &[u8], out: &mut Vec<u8>) {
    put_varint(out, body.len() as u64);
    let at = out.len();
    out.resize(at + lz4_flex::block::get_maximum_output_size(body.len()), 0);
    let n =
        lz4_flex::block::compress_into(body, &mut out[at..]).expect("output sized by LZ4's bound");
    out.truncate(at + n);
}

/// Whether `sample` compresses by at least `PROBE_MIN_SAVING` with LZ4.
fn compresses(sample: &[u8], scratch: &mut Vec<u8>) -> bool {
    scratch.clear();
    lz4_compress(sample, scratch);
    (scratch.len() as f64) < sample.len() as f64 * (1.0 - PROBE_MIN_SAVING)
}

/// Decompresses one lane direction's frames, and measures how fast.
pub struct Decoder {
    zstd: ZDec<'static>,
    buf: Vec<u8>,
    rate: [f64; 2],
    last: Option<Codec>,
    measure: bool,
}

impl Decoder {
    pub fn new(measure: bool) -> Result<Decoder> {
        let mut zstd = ZDec::new().map_err(Error::codec)?;
        zstd.set_parameter(DParameter::WindowLogMax(WINDOW_LOG))
            .map_err(Error::codec)?;
        Ok(Decoder {
            zstd,
            buf: Vec::new(),
            rate: [0.0; 2],
            last: None,
            measure,
        })
    }

    /// The uncompressed body of a frame with `flags`: `body` itself when it is not compressed.
    pub fn decode<'b>(&'b mut self, flags: u8, body: &'b [u8]) -> Result<&'b [u8]> {
        let Some(codec) = Codec::from_flags(flags) else {
            return Ok(body);
        };
        let t = Instant::now();
        match codec {
            Codec::Zstd => {
                self.buf.clear();
                zstd_decompress(&mut self.zstd, body, &mut self.buf)?
            }
            Codec::Lz4 => lz4_decompress(body, &mut self.buf)?,
        }
        if self.measure && self.buf.len() >= TIMED_MIN {
            let r = self.buf.len() as f64 / t.elapsed().as_secs_f64().max(1e-9);
            let slot = &mut self.rate[codec as usize];
            *slot = if *slot == 0.0 { r } else { ewma(*slot, r) };
        }
        self.last = Some(codec);
        Ok(&self.buf)
    }

    /// The decompression rate to report in ACK: of the codec of the last compressed frame; 0
    /// when not measured yet.
    pub fn rate(&self) -> u64 {
        self.last.map_or(0, |c| self.rate[c as usize] as u64)
    }
}

fn zstd_decompress(z: &mut ZDec<'static>, body: &[u8], out: &mut Vec<u8>) -> Result<()> {
    let mut input = InBuffer::around(body);
    loop {
        out.reserve(64 << 10);
        let cap = out.capacity();
        let mut o = OutBuffer::around_pos(out, out.len());
        z.run(&mut input, &mut o).map_err(Error::codec)?;
        let full = o.pos() == cap;
        if out.len() > MAX_FRAME {
            return Err(Error::Decompressed);
        }
        if input.pos() == body.len() && !full {
            return Ok(());
        }
    }
}

fn lz4_decompress(body: &[u8], out: &mut Vec<u8>) -> Result<()> {
    let mut r = Reader::new(body);
    let len = r.varint()?;
    if len > MAX_FRAME as u64 {
        return Err(Error::Decompressed);
    }
    let block = &body[body.len() - r.remaining()..];
    // Reused: only growth is zero-filled.
    if out.len() < len as usize {
        out.resize(len as usize, 0);
    }
    out.truncate(len as usize);
    let n = lz4_flex::block::decompress_into(block, out).map_err(Error::codec)?;
    if n != len as usize {
        return Err(Error::Codec(format!(
            "lz4 block of {n} bytes, {len} announced"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use acola_proto::Frame;
    use acola_proto::fuzz::Rng;

    fn source(n: usize, seed: u64) -> Vec<u8> {
        let words = [
            "fn ", "let ", "struct ", "impl ", "return ", "self", "(&mut ", ");\n", "    ",
        ];
        let mut rng = Rng(seed);
        let mut v = Vec::new();
        while v.len() < n {
            v.extend_from_slice(words[rng.below(words.len())].as_bytes());
            v.extend_from_slice(format!("x{}", rng.below(300)).as_bytes());
        }
        v.truncate(n);
        v
    }

    fn fixed(cfg: Config) -> Config {
        Config {
            measure: false,
            ..cfg
        }
    }

    /// Task 3.2: frames compressed by either codec, interleaved with raw ones, decode in order.
    #[test]
    fn round_trips_with_interleaved_raw_frames() {
        let mut enc = Encoder::new(fixed(Config::default())).unwrap();
        let mut dec = Decoder::new(false).unwrap();
        let mut rng = Rng(7);
        let mut wire = Vec::new();
        let mut sent = Vec::new();
        let mut used = std::collections::HashSet::new();
        for i in 0..400u64 {
            let n = rng.below(70_000);
            let body = if rng.below(4) == 0 {
                rng.bytes(n)
            } else {
                source(n, i)
            };
            let raw = rng.below(5) == 0;
            // Link rates where raw, LZ4 and each zstd level win.
            let link = [1e9, 150e6, 6e6, 1e5][rng.below(4)];
            let e = enc.encode(0x18, &body, raw, link, &mut wire).unwrap();
            used.insert(e.codec);
            sent.push(body);
        }
        assert!(
            used.contains(&None)
                && used.contains(&Some(Codec::Lz4))
                && used.contains(&Some(Codec::Zstd))
        );
        let mut rest = &wire[..];
        for want in &sent {
            let (f, n) = Frame::split(rest).unwrap().unwrap();
            assert_eq!(dec.decode(f.flags, f.body).unwrap(), &want[..]);
            rest = &rest[n..];
        }
        assert!(rest.is_empty());
    }

    #[test]
    fn rule_follows_the_link_rate() {
        let enc = Encoder::new(fixed(Config::default())).unwrap();
        assert_eq!(enc.choose(10e9), None);
        assert_eq!(enc.choose(125e6), Some((Codec::Lz4, 0)));
        assert!(matches!(enc.choose(6e6), Some((Codec::Zstd, _))));
        let slow = enc.choose(0.5e6).unwrap();
        assert_eq!(slow, (Codec::Zstd, 2), "highest level on a slow link");
        let only_lz4 = Encoder::new(fixed(Config {
            zstd: false,
            ..Config::default()
        }))
        .unwrap();
        assert_eq!(only_lz4.choose(6e6), Some((Codec::Lz4, 0)));
    }

    #[test]
    fn random_data_and_raw_flagged_bodies_go_raw() {
        let mut enc = Encoder::new(fixed(Config::default())).unwrap();
        let mut out = Vec::new();
        let random = Rng(3).bytes(64 << 10);
        assert_eq!(
            enc.encode(0x18, &random, false, 6e6, &mut out)
                .unwrap()
                .codec,
            None
        );
        let text = source(64 << 10, 1);
        assert_eq!(
            enc.encode(0x18, &text, true, 6e6, &mut out).unwrap().codec,
            None
        );
        let e = enc.encode(0x18, &text, false, 6e6, &mut out).unwrap();
        assert_eq!(e.codec, Some(Codec::Zstd));
        assert!(e.wire < text.len() / 2);
        assert_eq!(
            enc.encode(0x02, &text[..MIN_COMPRESS - 1], false, 6e6, &mut out)
                .unwrap()
                .codec,
            None
        );
        // Below the probe's size, a body LZ4 does not shrink goes raw.
        let small = Rng(4).bytes(2048);
        let e = enc.encode(0x18, &small, false, 300e6, &mut out).unwrap();
        assert_eq!((e.codec, e.wire), (None, small.len() + 4));
    }

    #[test]
    fn probes_lz4_while_raw() {
        let mut enc = Encoder::new(fixed(Config::default())).unwrap();
        let text = source(8 << 10, 1);
        let mut out = Vec::new();
        let n = (0..10 * PROBE_EVERY)
            .filter(|_| {
                enc.encode(0x18, &text, false, 10e9, &mut out)
                    .unwrap()
                    .codec
                    .is_some()
            })
            .count();
        assert!((9..=10).contains(&n), "{n}");
    }

    #[test]
    fn measured_speeds_replace_the_start() {
        let mut enc = Encoder::new(Config::default()).unwrap();
        let text = source(64 << 10, 2);
        let mut out = Vec::new();
        for _ in 0..50 {
            enc.encode(0x18, &text, false, 150e6, &mut out).unwrap();
        }
        let (lz4, _) = enc.estimates();
        assert_ne!(lz4, Start::default().lz4);
        enc.peer_decompress(Codec::Lz4, 1);
        assert!(enc.estimates().0.decompress < Start::default().lz4.decompress);
    }

    #[test]
    fn malformed_bodies_are_errors() {
        let mut dec = Decoder::new(true).unwrap();
        assert!(dec.decode(flags::FAST, &[]).is_err());
        assert!(dec.decode(flags::FAST, &[5, 0xff, 1]).is_err());
        let mut big = Vec::new();
        put_varint(&mut big, MAX_FRAME as u64 + 1);
        assert!(matches!(
            dec.decode(flags::FAST, &big),
            Err(Error::Decompressed)
        ));
        assert!(dec.decode(flags::ZSTD, b"not zstd at all").is_err());
        // Over 16 MiB of zeros in one zstd frame.
        let bomb = zstd::bulk::compress(&vec![0u8; MAX_FRAME + 4096], 1).unwrap();
        let mut dec = Decoder::new(true).unwrap();
        assert!(matches!(
            dec.decode(flags::ZSTD, &bomb),
            Err(Error::Decompressed)
        ));
    }
}
