//! Task 1.3: does a small frame wait behind unacknowledged data (Nagle) on an ssh session?
//!   ssh-nagle local REPS -- CMD...    run the tests through CMD, e.g. ssh -T host /path/ssh-nagle remote
//!   ssh-nagle remote                  the far end (sets its stdin raw if it is a tty)
//!   ssh-nagle proxy HOST PORT [nagle] ssh ProxyCommand; sets TCP_NODELAY unless `nagle` (a control)
//! Each test sends a first frame (64 bytes or bulk), then 5 ms later a 64-byte frame, and reports
//! how long after the first frame's last byte the small one arrived. After a 64-byte frame that is
//! about 5 ms without Nagle, and a round trip or more with it (a delayed ACK may add to it). After
//! bulk data it tells nothing apart: with Nagle the bulk data's tail waits too, and the small frame
//! arrives with it.

use std::fs::File;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::fd::AsFd;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const SMALL: usize = 64;
const GAP: Duration = Duration::from_millis(5);
const READY: &[u8] = b"H\x05\0\0\0ready";

/// A frame: kind, little-endian u32 length, payload.
fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(5 + payload.len());
    v.push(kind);
    v.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    v.extend_from_slice(payload);
    v
}

/// One write per frame, so the Nagle test sees each frame as one send.
fn send(w: &mut impl Write, frame: &[u8]) {
    w.write_all(frame).unwrap();
    w.flush().unwrap();
}

fn read_frame(r: &mut impl Read) -> Option<(u8, Vec<u8>)> {
    let mut h = [0u8; 5];
    r.read_exact(&mut h).ok()?;
    let mut p = vec![0u8; u32::from_le_bytes(h[1..5].try_into().unwrap()) as usize];
    r.read_exact(&mut p).ok()?;
    Some((h[0], p))
}

/// Unbuffered handles on stdin and stdout (std's stdout is line-buffered).
fn std_file(fd: impl AsFd) -> File {
    File::from(fd.as_fd().try_clone_to_owned().unwrap())
}

fn remote() {
    unsafe {
        if libc::isatty(0) == 1 {
            let mut t: libc::termios = std::mem::zeroed();
            libc::tcgetattr(0, &mut t);
            libc::cfmakeraw(&mut t);
            libc::tcsetattr(0, libc::TCSANOW, &t);
        }
    }
    let (mut input, mut out) = (std_file(std::io::stdin()), std_file(std::io::stdout()));
    let small = frame(b'S', &[b's'; SMALL]);
    send(&mut out, READY);
    while let Some((kind, p)) = read_frame(&mut input) {
        match kind {
            b'P' => send(&mut out, &frame(b'P', &p)),
            b'D' => {
                let bulk = u32::from_le_bytes(p[..4].try_into().unwrap()) as usize;
                send(&mut out, &frame(b'B', &vec![b'b'; bulk]));
                thread::sleep(GAP);
                send(&mut out, &small);
            }
            // the first frame of an up test is its request, so no small frame goes ahead of it
            b'B' => {
                let t = Instant::now();
                read_frame(&mut input).unwrap();
                send(
                    &mut out,
                    &frame(b'R', &(t.elapsed().as_micros() as u64).to_le_bytes()),
                );
            }
            _ => break,
        }
    }
}

fn proxy(host: &str, port: &str, nagle: bool) {
    let s = TcpStream::connect(format!("{host}:{port}")).unwrap();
    s.set_nodelay(!nagle).unwrap();
    let mut s2 = s.try_clone().unwrap();
    thread::spawn(move || {
        std::io::copy(&mut std::io::stdin().lock(), &mut s2).ok();
        s2.shutdown(std::net::Shutdown::Write).ok();
    });
    std::io::copy(&mut &s, &mut std_file(std::io::stdout())).ok();
}

fn stats(mut v: Vec<f64>) -> String {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let median = if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    };
    format!(
        "median {:6.1} ms, min {:6.1}, max {:6.1}",
        median,
        v[0],
        v[v.len() - 1]
    )
}

fn local(reps: usize, cmd: &[String]) {
    let mut child = Command::new(&cmd[0])
        .args(&cmd[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut w = child.stdin.take().unwrap();
    let mut r = child.stdout.take().unwrap();
    // a pty may echo or add bytes before the far end has set raw mode: skip to the ready frame
    let mut window = [0u8; READY.len()];
    while window != READY {
        window.rotate_left(1);
        if r.read_exact(&mut window[READY.len() - 1..]).is_err() {
            eprintln!("ssh-nagle: the far end ended before it was ready");
            std::process::exit(1);
        }
    }
    let pause = || thread::sleep(Duration::from_millis(400));
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let small = frame(b'S', &[b's'; SMALL]);

    let ping = frame(b'P', &[0u8; 8]);
    let mut rtt = Vec::new();
    for _ in 0..reps {
        pause();
        let t = Instant::now();
        send(&mut w, &ping);
        read_frame(&mut r).unwrap();
        rtt.push(ms(t.elapsed()));
    }
    println!("idle round trip, 8-byte frame:            {}", stats(rtt));

    for first in [SMALL, 64 << 10, 1 << 20] {
        let what = if first < 1024 {
            format!("{first} B")
        } else {
            format!("{} KiB", first >> 10)
        };
        let gap = GAP.as_millis();
        let down_req = frame(b'D', &(first as u32).to_le_bytes());
        let mut down = Vec::new();
        for _ in 0..reps {
            pause();
            send(&mut w, &down_req);
            read_frame(&mut r).unwrap();
            let t = Instant::now();
            read_frame(&mut r).unwrap();
            down.push(ms(t.elapsed()));
        }
        println!("down: 64 B {gap} ms after {what:>8}: {}", stats(down));
        let bulk = frame(b'B', &vec![b'b'; first]);
        let mut up = Vec::new();
        for _ in 0..reps {
            pause();
            send(&mut w, &bulk);
            thread::sleep(GAP);
            send(&mut w, &small);
            let (_, p) = read_frame(&mut r).unwrap();
            up.push(u64::from_le_bytes(p[..8].try_into().unwrap()) as f64 / 1e3);
        }
        println!("up:   64 B {gap} ms after {what:>8}: {}", stats(up));
    }
    send(&mut w, &frame(b'Q', &[]));
    drop(w);
    child.wait().ok();
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("remote") => remote(),
        Some("proxy") if a.len() >= 4 => {
            proxy(&a[2], &a[3], a.get(4).is_some_and(|s| s == "nagle"))
        }
        Some("local") => {
            let reps = a
                .get(2)
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|&n| n > 0);
            let cmd = a.iter().position(|s| s == "--").map(|i| &a[i + 1..]);
            match (reps, cmd) {
                (Some(reps), Some(cmd)) if !cmd.is_empty() => local(reps, cmd),
                _ => usage(),
            }
        }
        _ => usage(),
    }
}

fn usage() {
    eprintln!("usage: ssh-nagle local REPS(>0) -- CMD... | remote | proxy HOST PORT [nagle]");
    std::process::exit(2);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let mut bytes = frame(b'B', &[7u8; 70000]);
        bytes.extend_from_slice(&frame(b'Q', &[]));
        let mut r = &bytes[..];
        assert_eq!(read_frame(&mut r), Some((b'B', vec![7u8; 70000])));
        assert_eq!(read_frame(&mut r), Some((b'Q', vec![])));
        assert_eq!(read_frame(&mut r), None);
        assert_eq!(frame(b'H', b"ready"), READY);
    }

    #[test]
    fn stats_median_min_max() {
        assert_eq!(
            stats(vec![3.0, 1.0, 2.0]),
            "median    2.0 ms, min    1.0, max    3.0"
        );
        assert_eq!(
            stats(vec![4.0, 1.0, 2.0, 3.0]),
            "median    2.5 ms, min    1.0, max    4.0"
        );
    }
}
