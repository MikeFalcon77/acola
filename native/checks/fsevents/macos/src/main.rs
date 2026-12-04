//! FSEvents checks for design.md D3, D11, D22 (task 1.4). macOS only, no crates.
//!
//! fsevents-check now
//! fsevents-check uuid PATH
//! fsevents-check history PATH SINCE_ID [SECONDS]   file-level events since SINCE_ID until HistoryDone
//! fsevents-check purge PATH UP_TO_ID               FSEventsPurgeEventsForDeviceUpToEventId
//! fsevents-check inodes DIR ROUNDS                 does a new file get a deleted file's inode?
//!
//! LIVE=1 keeps the stream open for SECONDS after HistoryDone.
//! SLOW_MS=N delays each callback, to provoke dropped events (MustScanSubDirs).

use std::collections::HashSet;
use std::ffi::{CStr, CString, c_char, c_void};
use std::os::unix::fs::MetadataExt;
use std::time::{Duration, Instant};

type CFRef = *const c_void;
type Id = u64;

#[repr(C)]
struct Context {
    version: isize,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    copy_description: *const c_void,
}

type Callback = extern "C" fn(CFRef, *mut c_void, usize, *mut c_void, *const u32, *const Id);

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn FSEventsGetCurrentEventId() -> Id;
    fn FSEventsCopyUUIDForDevice(dev: i32) -> CFRef;
    fn FSEventsPurgeEventsForDeviceUpToEventId(dev: i32, id: Id) -> u8;
    fn FSEventStreamCreate(
        alloc: CFRef,
        cb: Callback,
        ctx: *const Context,
        paths: CFRef,
        since: Id,
        latency: f64,
        flags: u32,
    ) -> CFRef;
    fn FSEventStreamScheduleWithRunLoop(s: CFRef, rl: CFRef, mode: CFRef);
    fn FSEventStreamStart(s: CFRef) -> u8;
    fn FSEventStreamStop(s: CFRef);
    fn FSEventStreamInvalidate(s: CFRef);
    fn FSEventStreamRelease(s: CFRef);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: CFRef;
    static kCFTypeArrayCallBacks: c_void;
    fn CFStringCreateWithCString(a: CFRef, s: *const c_char, enc: u32) -> CFRef;
    fn CFArrayCreate(a: CFRef, v: *const CFRef, n: isize, cb: *const c_void) -> CFRef;
    fn CFRunLoopGetCurrent() -> CFRef;
    fn CFRunLoopRunInMode(mode: CFRef, secs: f64, ret: u8) -> i32;
    fn CFUUIDCreateString(a: CFRef, u: CFRef) -> CFRef;
    fn CFStringGetCString(s: CFRef, buf: *mut c_char, n: isize, enc: u32) -> u8;
    fn CFRelease(r: CFRef);
}

const UTF8: u32 = 0x0800_0100;
const NO_DEFER: u32 = 0x02;
const FILE_EVENTS: u32 = 0x10;
const HISTORY_DONE: u32 = 0x10;

const FLAGS: &[(u32, &str)] = &[
    (0x1, "MustScanSubDirs"),
    (0x2, "UserDropped"),
    (0x4, "KernelDropped"),
    (0x8, "EventIdsWrapped"),
    (0x10, "HistoryDone"),
    (0x20, "RootChanged"),
    (0x40, "Mount"),
    (0x80, "Unmount"),
    (0x100, "Created"),
    (0x200, "Removed"),
    (0x400, "InodeMetaMod"),
    (0x800, "Renamed"),
    (0x1000, "Modified"),
    (0x2000, "FinderInfoMod"),
    (0x4000, "ChangeOwner"),
    (0x8000, "XattrMod"),
    (0x10000, "IsFile"),
    (0x20000, "IsDir"),
    (0x40000, "IsSymlink"),
    (0x80000, "OwnEvent"),
    (0x100000, "IsHardlink"),
    (0x200000, "IsLastHardlink"),
    (0x400000, "Cloned"),
];

fn flag_names(f: u32) -> String {
    let v: Vec<&str> = FLAGS.iter().filter(|(b, _)| f & b != 0).map(|(_, n)| *n).collect();
    if v.is_empty() { "None".into() } else { v.join(",") }
}

struct State {
    done: bool,
    events: usize,
}

extern "C" fn callback(
    _s: CFRef,
    info: *mut c_void,
    n: usize,
    paths: *mut c_void,
    flags: *const u32,
    ids: *const Id,
) {
    let st = unsafe { &mut *(info as *mut State) };
    let paths = paths as *const *const c_char;
    if let Ok(ms) = std::env::var("SLOW_MS") {
        std::thread::sleep(Duration::from_millis(ms.parse().unwrap()));
    }
    for i in 0..n {
        let (p, f, id) = unsafe {
            (CStr::from_ptr(*paths.add(i)).to_string_lossy(), *flags.add(i), *ids.add(i))
        };
        println!("{id}\t{}\t{p}", flag_names(f));
        st.events += 1;
        if f & HISTORY_DONE != 0 {
            st.done = true;
        }
    }
}

fn dev(path: &str) -> i32 {
    std::fs::metadata(path).expect("stat").dev() as i32
}

fn uuid(path: &str) -> String {
    unsafe {
        let u = FSEventsCopyUUIDForDevice(dev(path));
        if u.is_null() {
            return "none".into();
        }
        let s = CFUUIDCreateString(std::ptr::null(), u);
        let mut buf = [0 as c_char; 64];
        CFStringGetCString(s, buf.as_mut_ptr(), 64, UTF8);
        CFRelease(s);
        CFRelease(u);
        CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
    }
}

fn history(path: &str, since: Id, secs: f64) {
    let mut st = State { done: false, events: 0 };
    let ctx = Context {
        version: 0,
        info: &mut st as *mut State as *mut c_void,
        retain: std::ptr::null(),
        release: std::ptr::null(),
        copy_description: std::ptr::null(),
    };
    let c = CString::new(path).unwrap();
    unsafe {
        let s = CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8);
        let arr = CFArrayCreate(std::ptr::null(), &s, 1, &kCFTypeArrayCallBacks);
        let stream = FSEventStreamCreate(
            std::ptr::null(),
            callback,
            &ctx,
            arr,
            since,
            0.0,
            FILE_EVENTS | NO_DEFER,
        );
        FSEventStreamScheduleWithRunLoop(stream, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
        assert!(FSEventStreamStart(stream) != 0, "FSEventStreamStart failed");
        let start = Instant::now();
        let live = std::env::var_os("LIVE").is_some();
        while (live || !st.done) && start.elapsed() < Duration::from_secs_f64(secs) {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.1, 0);
        }
        let to_done = start.elapsed();
        FSEventStreamStop(stream);
        FSEventStreamInvalidate(stream);
        FSEventStreamRelease(stream);
        CFRelease(arr);
        CFRelease(s);
        eprintln!(
            "history: {} events, HistoryDone {} after {:?}",
            st.events,
            if st.done { "seen" } else { "NOT seen" },
            to_done
        );
    }
}

fn inodes(dir: &str, rounds: usize) {
    // Single create/delete pairs, then batches: free a range of inodes, then allocate again.
    let mut seen = HashSet::new();
    let mut reused = 0;
    for i in 0..rounds {
        let p = format!("{dir}/f{i}");
        std::fs::write(&p, b"x").unwrap();
        let ino = std::fs::metadata(&p).unwrap().ino();
        if !seen.insert(ino) {
            reused += 1;
        }
        std::fs::remove_file(&p).unwrap();
    }
    for b in 0..rounds / 100 {
        let names: Vec<String> = (0..100).map(|i| format!("{dir}/b{b}_{i}")).collect();
        for p in &names {
            std::fs::write(p, b"x").unwrap();
            if !seen.insert(std::fs::metadata(p).unwrap().ino()) {
                reused += 1;
            }
        }
        for p in &names {
            std::fs::remove_file(p).unwrap();
        }
    }
    let (lo, hi) = (seen.iter().min().unwrap(), seen.iter().max().unwrap());
    println!("inodes: {} distinct, {reused} reused, range {lo}..{hi}", seen.len());
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("now") => println!("{}", unsafe { FSEventsGetCurrentEventId() }),
        Some("uuid") => println!("{}", uuid(&a[2])),
        Some("history") => history(
            &a[2],
            a[3].parse().unwrap(),
            a.get(4).map_or(10.0, |s| s.parse().unwrap()),
        ),
        Some("purge") => {
            let ok = unsafe { FSEventsPurgeEventsForDeviceUpToEventId(dev(&a[2]), a[3].parse().unwrap()) };
            println!("purge: {}", if ok != 0 { "ok" } else { "refused" });
        }
        Some("inodes") => inodes(&a[2], a[3].parse().unwrap()),
        _ => {
            eprintln!("usage: now | uuid PATH | history PATH SINCE [SECS] | purge PATH ID | inodes DIR N");
            std::process::exit(2);
        }
    }
}
