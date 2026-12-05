//! `notify` with inotify on Linux, for design.md D22 (task 1.4).
//!
//! notify-check [BASE]   runs in a fresh directory under BASE (default /tmp) and removes it
//!
//! Exits 1 if an expected event is missing, except those of the race in phase 1.
//!
//! Phase 1: create, modify, rename and delete files and directories in nested directories,
//! including directories made right after their parent; checks that every path shows up with the
//! expected kind.
//! Phase 2: the same new directories with 100 ms pauses after each mkdir.
//! Phase 3: 300 ms after phase 1's racing mkdirs, are later changes in those directories seen?
//! Phase 4: overflow: notify's own thread is stalled while more events than inotify's queue holds
//! are made; reports whether notify delivers a Rescan flag.

use notify::event::{EventKind, Flag, ModifyKind, RenameMode};
use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

type Seen = Vec<(PathBuf, &'static str)>;

fn kind(k: &EventKind) -> &'static str {
    match k {
        EventKind::Create(_) => "create",
        EventKind::Modify(ModifyKind::Data(_)) => "modify-data",
        EventKind::Modify(ModifyKind::Metadata(_)) => "modify-meta",
        EventKind::Modify(ModifyKind::Name(RenameMode::From)) => "rename-from",
        EventKind::Modify(ModifyKind::Name(RenameMode::To)) => "rename-to",
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) => "rename-both",
        EventKind::Modify(_) => "modify-other",
        EventKind::Remove(_) => "remove",
        EventKind::Access(_) => "access",
        _ => "other",
    }
}

/// Events until `quiet` passes without one, as (path, kind) without Access events.
fn drain(rx: &Receiver<notify::Result<Event>>, quiet: Duration, root: &PathBuf, print: bool) -> Seen {
    let mut seen = Vec::new();
    while let Ok(r) = rx.recv_timeout(quiet) {
        let e = r.expect("watch error");
        let k = kind(&e.kind);
        if k == "access" {
            continue;
        }
        for p in e.paths {
            let rel = p.strip_prefix(root).unwrap_or(&p).to_path_buf();
            if print {
                println!("{k:<12} {}", rel.display());
            }
            seen.push((rel, k));
        }
    }
    seen
}

fn check(phase: &str, seen: &Seen, want: &[(&str, &str)]) -> usize {
    let missing: Vec<_> = want
        .iter()
        .filter(|(p, k)| !seen.iter().any(|(sp, sk)| sp == &PathBuf::from(p) && sk == k))
        .collect();
    for (p, k) in &missing {
        println!("MISSING      {k} {p}");
    }
    println!("{phase}: {} of {} expected events missing", missing.len(), want.len());
    missing.len()
}

/// Removes the check's directory however main ends.
struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn main() {
    let base = std::env::args().nth(1).unwrap_or_else(|| "/tmp".into());
    let root = PathBuf::from(base).join(format!("notify-check-{}", std::process::id()));
    fs::create_dir_all(root.join("a/b")).unwrap();
    let root = root.canonicalize().unwrap();
    let cleanup = Cleanup(root.clone());
    fs::write(root.join("a/b/old.c"), "1").unwrap();
    let r = |p: &str| root.join(p);
    let quiet = Duration::from_millis(500);

    // The handler runs on notify's inotify thread; while `stall` is set it blocks that thread.
    let (tx, rx) = channel();
    let stall = Arc::new(AtomicBool::new(false));
    let st = stall.clone();
    let handler = move |ev| {
        while st.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = tx.send(ev);
    };
    let mut w = RecommendedWatcher::new(handler, Config::default()).unwrap();
    w.watch(&root, RecursiveMode::Recursive).unwrap();

    // Phase 1
    fs::write(r("a/b/new.c"), "x").unwrap(); // create in nested dir
    fs::write(r("a/b/old.c"), "22").unwrap(); // modify
    fs::rename(r("a/b/new.c"), r("a/renamed.c")).unwrap(); // rename across dirs
    fs::create_dir_all(r("a/n1/n2")).unwrap(); // new nested dirs after the watch started
    fs::write(r("a/n1/n2/deep.c"), "d").unwrap(); // file in a dir that did not exist
    fs::rename(r("a/n1"), r("a/m1")).unwrap(); // directory rename
    fs::write(r("a/m1/n2/deep.c"), "dd").unwrap(); // modify under the renamed dir
    fs::remove_file(r("a/b/old.c")).unwrap(); // delete
    fs::create_dir_all(r("k1/k2")).unwrap(); // racing mkdirs kept for phase 3
    fs::write(r("k1/k2/f.c"), "k").unwrap();
    let seen = drain(&rx, quiet, &root, true);
    let mut missing = check(
        "phase 1",
        &seen,
        &[
            ("a/b/new.c", "create"),
            ("a/b/old.c", "modify-data"),
            ("a/b/new.c", "rename-from"),
            ("a/renamed.c", "rename-to"),
            ("a/n1", "create"),
            ("a/n1", "rename-from"),
            ("a/m1", "rename-to"),
            ("a/b/old.c", "remove"),
            ("k1", "create"),
        ],
    );
    // Made before notify watches their directory: missing here is the race, not a failure.
    check(
        "phase 1 race",
        &seen,
        &[
            ("a/n1/n2", "create"),
            ("a/n1/n2/deep.c", "create"),
            ("a/m1/n2/deep.c", "modify-data"),
            ("k1/k2", "create"),
            ("k1/k2/f.c", "create"),
        ],
    );
    fs::remove_dir_all(r("a/m1")).unwrap();
    let seen = drain(&rx, quiet, &root, false);
    missing += check(
        "phase 1 removal",
        &seen,
        &[("a/m1/n2/deep.c", "remove"), ("a/m1/n2", "remove"), ("a/m1", "remove")],
    );

    // Phase 2
    let pause = Duration::from_millis(100);
    fs::create_dir(r("p")).unwrap();
    std::thread::sleep(pause);
    fs::write(r("p/f.c"), "x").unwrap();
    fs::create_dir(r("p/q")).unwrap();
    std::thread::sleep(pause);
    fs::write(r("p/q/g.c"), "x").unwrap();
    let seen = drain(&rx, quiet, &root, false);
    missing += check("phase 2 (100 ms pauses)", &seen, &[("p/f.c", "create"), ("p/q/g.c", "create")]);

    // Phase 3: the racing directories, well after their creation
    fs::write(r("k1/k2/f.c"), "kk").unwrap();
    fs::write(r("k1/k2/g.c"), "g").unwrap();
    fs::create_dir(r("k1/k2/k3")).unwrap();
    std::thread::sleep(pause);
    fs::write(r("k1/k2/k3/h.c"), "h").unwrap();
    let seen = drain(&rx, quiet, &root, false);
    missing += check(
        "phase 3 (later changes in raced dirs)",
        &seen,
        &[
            ("k1/k2/f.c", "modify-data"),
            ("k1/k2/g.c", "create"),
            ("k1/k2/k3", "create"),
            ("k1/k2/k3/h.c", "create"),
        ],
    );

    // Phase 4
    let max: usize = fs::read_to_string("/proc/sys/fs/inotify/max_queued_events")
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(16384);
    let n = 2 * max + 1000;
    fs::create_dir(r("flood")).unwrap();
    std::thread::sleep(pause);
    drain(&rx, quiet, &root, false);
    // Stall the handler first, then make one event so notify's thread blocks in it.
    stall.store(true, Ordering::Relaxed);
    fs::write(r("flood/first"), "").unwrap();
    std::thread::sleep(pause);
    let t = Instant::now();
    for i in 0..n {
        fs::write(r(&format!("flood/{i}")), "").unwrap();
    }
    let made = t.elapsed();
    stall.store(false, Ordering::Relaxed);
    let (mut events, mut rescan) = (0, 0);
    while let Ok(ev) = rx.recv_timeout(Duration::from_secs(1)) {
        events += 1;
        if ev.is_ok_and(|e| e.flag() == Some(Flag::Rescan)) {
            rescan += 1;
        }
    }
    println!(
        "phase 4: {n} files in {made:?} with notify's thread stalled (max_queued_events {max}), \
         {events} events, {rescan} with Rescan"
    );
    drop(w);
    drop(cleanup);
    std::process::exit(if missing == 0 { 0 } else { 1 });
}
