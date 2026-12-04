//! Task 3.2: ratio and speed of the link's codec candidates on source files.
//!   codecs-check [--frame BYTES] DIR...
//! Every regular file under DIR is cut into frames as the link cuts bulk data (default 23 KiB, the
//! cut on a WAN link at 6 MB/s); each codec compresses the frames in order, one thread, as one lane
//! would: zstd as one stream flushed per frame (8 MiB window), LZ4 per frame alone and with the
//! previous 64 KiB of LZ4 frames as history, Snappy per frame. Prints ratio and compress and
//! decompress speeds in MB/s of uncompressed data, best of 3 runs.

use std::path::Path;
use std::time::{Duration, Instant};

use zstd::stream::raw::{CParameter, DParameter, Decoder, Encoder, InBuffer, Operation, OutBuffer};

const HISTORY: usize = 64 << 10;

fn files(dir: &Path, out: &mut Vec<Vec<u8>>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            files(&e.path(), out);
        } else if t.is_file()
            && let Ok(b) = std::fs::read(e.path())
            && !b.is_empty()
        {
            out.push(b);
        }
    }
}

trait Codec {
    fn name(&self) -> String;
    fn compress(&mut self, frame: &[u8], out: &mut Vec<u8>);
    fn decompress(&mut self, body: &[u8], len: usize, out: &mut Vec<u8>);
}

struct Zstd {
    level: i32,
    enc: Encoder<'static>,
    dec: Decoder<'static>,
}

impl Zstd {
    fn new(level: i32) -> Zstd {
        let mut enc = Encoder::new(level).unwrap();
        enc.set_parameter(CParameter::WindowLog(23)).unwrap();
        let mut dec = Decoder::new().unwrap();
        dec.set_parameter(DParameter::WindowLogMax(23)).unwrap();
        Zstd { level, enc, dec }
    }
}

impl Codec for Zstd {
    fn name(&self) -> String {
        format!("zstd -{} stream", self.level)
    }
    fn compress(&mut self, frame: &[u8], out: &mut Vec<u8>) {
        out.clear();
        out.reserve(zstd::zstd_safe::compress_bound(frame.len()) + 64);
        let mut input = InBuffer::around(frame);
        while input.pos() < frame.len() {
            let mut o = OutBuffer::around_pos(out, out.len());
            self.enc.run(&mut input, &mut o).unwrap();
            if out.capacity() - out.len() < 1024 {
                out.reserve(64 << 10);
            }
        }
        loop {
            let mut o = OutBuffer::around_pos(out, out.len());
            let left = self.enc.flush(&mut o).unwrap();
            if left == 0 {
                break;
            }
            out.reserve(64 << 10);
        }
    }
    fn decompress(&mut self, body: &[u8], len: usize, out: &mut Vec<u8>) {
        out.clear();
        out.reserve(len);
        let mut input = InBuffer::around(body);
        while input.pos() < body.len() || out.len() < len {
            let mut o = OutBuffer::around_pos(out, out.len());
            self.dec.run(&mut input, &mut o).unwrap();
        }
        assert_eq!(out.len(), len);
    }
}

struct Lz4 {
    linked: bool,
    enc_hist: Vec<u8>,
    dec_hist: Vec<u8>,
}

fn push_history(h: &mut Vec<u8>, data: &[u8]) {
    // Trimmed only now and then, so most frames copy nothing.
    if h.len() + data.len() > 4 * HISTORY {
        let keep = HISTORY.saturating_sub(data.len()).min(h.len());
        h.drain(..h.len() - keep);
    }
    h.extend_from_slice(data);
}

fn tail(h: &[u8]) -> &[u8] {
    &h[h.len().saturating_sub(HISTORY)..]
}

impl Codec for Lz4 {
    fn name(&self) -> String {
        if self.linked { "lz4 linked 64K".into() } else { "lz4 per frame".into() }
    }
    fn compress(&mut self, frame: &[u8], out: &mut Vec<u8>) {
        out.clear();
        out.resize(lz4_flex::block::get_maximum_output_size(frame.len()), 0);
        let n = if self.linked {
            let n = lz4_flex::block::compress_into_with_dict(frame, out, tail(&self.enc_hist)).unwrap();
            push_history(&mut self.enc_hist, frame);
            n
        } else {
            lz4_flex::block::compress_into(frame, out).unwrap()
        };
        out.truncate(n);
    }
    fn decompress(&mut self, body: &[u8], len: usize, out: &mut Vec<u8>) {
        out.clear();
        out.resize(len, 0);
        let n = if self.linked {
            let n = lz4_flex::block::decompress_into_with_dict(body, out, tail(&self.dec_hist)).unwrap();
            push_history(&mut self.dec_hist, &out[..n]);
            n
        } else {
            lz4_flex::block::decompress_into(body, out).unwrap()
        };
        assert_eq!(n, len);
    }
}

struct Snappy {
    enc: snap::raw::Encoder,
    dec: snap::raw::Decoder,
}

impl Codec for Snappy {
    fn name(&self) -> String {
        "snappy per frame".into()
    }
    fn compress(&mut self, frame: &[u8], out: &mut Vec<u8>) {
        out.clear();
        out.resize(snap::raw::max_compress_len(frame.len()), 0);
        let n = self.enc.compress(frame, out).unwrap();
        out.truncate(n);
    }
    fn decompress(&mut self, body: &[u8], len: usize, out: &mut Vec<u8>) {
        out.clear();
        out.resize(len, 0);
        let n = self.dec.decompress(body, out).unwrap();
        assert_eq!(n, len);
    }
}

fn run(codec: &mut dyn Codec, frames: &[&[u8]]) -> (usize, Duration, Duration) {
    let mut bodies = Vec::with_capacity(frames.len());
    let mut buf = Vec::new();
    let t = Instant::now();
    for f in frames {
        codec.compress(f, &mut buf);
        bodies.push(buf.clone());
    }
    let ct = t.elapsed();
    let t = Instant::now();
    for (b, f) in bodies.iter().zip(frames) {
        codec.decompress(b, f.len(), &mut buf);
    }
    let dt = t.elapsed();
    (bodies.iter().map(Vec::len).sum(), ct, dt)
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut frame = 23 << 10;
    if args.first().map(String::as_str) == Some("--frame") {
        frame = args[1].parse().expect("--frame BYTES");
        args.drain(..2);
    }
    let mut data = Vec::new();
    for d in &args {
        files(Path::new(d), &mut data);
    }
    let frames: Vec<&[u8]> = data.iter().flat_map(|f| f.chunks(frame)).collect();
    let total: usize = frames.iter().map(|f| f.len()).sum();
    println!(
        "{} files, {} frames of at most {} bytes, {:.1} MB",
        data.len(),
        frames.len(),
        frame,
        total as f64 / 1e6
    );
    let makers: Vec<Box<dyn Fn() -> Box<dyn Codec>>> = vec![
        Box::new(|| Box::new(Zstd::new(1))),
        Box::new(|| Box::new(Zstd::new(3))),
        Box::new(|| Box::new(Zstd::new(6))),
        Box::new(|| Box::new(Lz4 { linked: false, enc_hist: vec![], dec_hist: vec![] })),
        Box::new(|| Box::new(Lz4 { linked: true, enc_hist: vec![], dec_hist: vec![] })),
        Box::new(|| Box::new(Snappy { enc: snap::raw::Encoder::new(), dec: snap::raw::Decoder::new() })),
    ];
    println!("{:<18} {:>6} {:>10} {:>10}", "codec", "ratio", "comp MB/s", "dec MB/s");
    for make in &makers {
        let mut best = (0, Duration::MAX, Duration::MAX);
        let mut name = String::new();
        for _ in 0..3 {
            let mut c = make();
            name = c.name();
            let (n, ct, dt) = run(c.as_mut(), &frames);
            best = (n, best.1.min(ct), best.2.min(dt));
        }
        let mbs = |d: Duration| total as f64 / d.as_secs_f64() / 1e6;
        println!(
            "{:<18} {:>6.2} {:>10.0} {:>10.0}",
            name,
            total as f64 / best.0 as f64,
            mbs(best.1),
            mbs(best.2)
        );
    }
}
