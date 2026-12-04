//! `notify` with inotify on Linux, for design.md D22 (task 1.4).
//!
//! notify-check [BASE]   runs in a fresh directory under BASE (default /tmp) and removes it
//!
//! Phase 1: create, modify, rename and delete files and directories in nested directories,
//! including a directory created after the watch started; prints each event and checks that every
//! path shows up with the expected kind.
//! Phase 1b: the same with a pause after each mkdir.
//! Phase 2: overflow: a slow consumer and more events than inotify's queue holds; reports whether
//! notify delivers a Rescan flag.

use notify::event::{EventKind, Flag, ModifyKind, RenameMode};
use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

fn drain(rx: &Receiver<notify::Result<Event>>, quiet: Duration) -> Vec<Event> {
    let mut v = Vec::new();
    while let Ok(r) = rx.recv_timeout(quiet) {
        v.push(r.expect("watch error"));
    }
    v
}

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

fn main() {
    let base = std::env::args().nth(1).unwrap_or_else(|| "/tmp".into());
    let root = PathBuf::from(base).join(format!("notify-check-{}", std::process::id()));
    fs::create_dir_all(root.join("a/b")).unwrap();
    fs::write(root.join("a/b/old.c"), "1").unwrap();
    let root = root.canonicalize().unwrap();
    let r = |p: &str| root.join(p);

    let (tx, rx) = channel();
    let mut w = RecommendedWatcher::new(tx, Config::default()).unwrap();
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
    fs::remove_dir_all(r("a/m1")).unwrap(); // delete a tree
    let events = drain(&rx, Duration::from_millis(500));
    let mut seen: Vec<(String, &str)> = Vec::new();
    for e in &events {
        for p in &e.paths {
            let rel = p.strip_prefix(&root).unwrap_or(p).display().to_string();
            if kind(&e.kind) != "access" {
                println!("{:<12} {rel}", kind(&e.kind));
            }
            seen.push((rel, kind(&e.kind)));
        }
    }
    let want = [
        ("a/b/new.c", "create"),
        ("a/b/old.c", "modify-data"),
        ("a/b/new.c", "rename-from"),
        ("a/renamed.c", "rename-to"),
        ("a/n1", "create"),
        ("a/n1/n2", "create"),
        ("a/n1/n2/deep.c", "create"),
        ("a/n1", "rename-from"),
        ("a/m1", "rename-to"),
        ("a/m1/n2/deep.c", "modify-data"),
        ("a/b/old.c", "remove"),
        ("a/m1/n2/deep.c", "remove"),
        ("a/m1/n2", "remove"),
        ("a/m1", "remove"),
    ];
    let mut missing = 0;
    for (p, k) in want {
        if !seen.iter().any(|(sp, sk)| sp == p && *sk == k) {
            println!("MISSING      {k} {p}");
            missing += 1;
        }
    }
    println!("phase 1: {} events, {missing} of {} expected missing", events.len(), want.len());

    // Phase 1b: the same in a new directory, with a pause after mkdir for notify to add its watch
    fs::create_dir(r("p")).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    fs::write(r("p/f.c"), "x").unwrap();
    fs::create_dir(r("p/q")).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    fs::write(r("p/q/g.c"), "x").unwrap();
    let events = drain(&rx, Duration::from_millis(500));
    let got = |p: &str| events.iter().any(|e| e.paths.iter().any(|x| x == &r(p)) && kind(&e.kind) == "create");
    println!("phase 1b: with 100 ms pauses, p/f.c {}, p/q/g.c {}", got("p/f.c"), got("p/q/g.c"));

    // Phase 2: overflow
    let max = fs::read_to_string("/proc/sys/fs/inotify/max_queued_events").unwrap_or_default();
    let n = 2 * max.trim().parse::<usize>().unwrap_or(16384) + 1000;
    fs::create_dir(r("flood")).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let t = Instant::now();
    for i in 0..n {
        fs::write(r(&format!("flood/{i}")), "").unwrap();
    }
    let made = t.elapsed();
    let events = drain(&rx, Duration::from_millis(1000));
    let rescan = events.iter().filter(|e| e.flag() == Some(Flag::Rescan)).count();
    println!(
        "phase 2: {n} files in {made:?} (max_queued_events {}), {} events, {rescan} with Rescan",
        max.trim(),
        events.len()
    );
    drop(w);
    fs::remove_dir_all(&root).unwrap();
    std::process::exit(if missing == 0 { 0 } else { 1 });
}
