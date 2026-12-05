//! FSEvents checks for design.md D3, D11, D22 (task 1.4). macOS only, no crates.
//!
//! LIVE=1 keeps a history stream open for SECS after HistoryDone.
//! SLOW_MS=N delays each callback, to provoke dropped events (MustScanSubDirs).

use std::collections::HashSet;
use std::ffi::{CStr, CString, c_char, c_void};
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: fsevents-check
  now                       current event id
  uuid PATH                 FSEvents UUID of PATH's volume
  history PATH SINCE [SECS] file-level events under PATH since SINCE until HistoryDone
  purge PATH ID             purge the volume's history up to ID (needs root)
  inodes DIR N              do new files get deleted files' inode numbers?";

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

fn write_flags(out: &mut impl Write, f: u32) {
    let mut sep = "";
    for (_, name) in FLAGS.iter().filter(|(b, _)| f & b != 0) {
        let _ = write!(out, "{sep}{name}");
        sep = ",";
    }
    if sep.is_empty() {
        let _ = write!(out, "None");
    }
}

struct State {
    start: Instant,
    done_at: Option<Duration>,
    events: usize,
    slow: Option<Duration>,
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
    if let Some(d) = st.slow {
        std::thread::sleep(d);
    }
    let paths = paths as *const *const c_char;
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for i in 0..n {
        let (p, f, id) = unsafe { (CStr::from_ptr(*paths.add(i)), *flags.add(i), *ids.add(i)) };
        let _ = write!(out, "{id}\t");
        write_flags(&mut out, f);
        let _ = writeln!(out, "\t{}", p.to_string_lossy());
        st.events += 1;
        if f & HISTORY_DONE != 0 && st.done_at.is_none() {
            st.done_at = Some(st.start.elapsed());
        }
    }
}

fn dev(path: &str) -> i32 {
    std::fs::metadata(path).expect("stat").dev() as i32
}

fn uuid(path: &str) -> String {
    let u = unsafe { FSEventsCopyUUIDForDevice(dev(path)) };
    if u.is_null() {
        return "none".into();
    }
    let mut buf = [0 as c_char; 64];
    unsafe {
        let s = CFUUIDCreateString(std::ptr::null(), u);
        CFStringGetCString(s, buf.as_mut_ptr(), buf.len() as isize, UTF8);
        CFRelease(s);
        CFRelease(u);
        CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
    }
}

fn history(path: &str, since: Id, secs: f64) {
    let live = std::env::var_os("LIVE").is_some();
    let limit = Duration::from_secs_f64(secs);
    let start = Instant::now();
    // Owned by the raw pointer while the stream runs; the callback and this function use only it.
    let p = Box::into_raw(Box::new(State {
        start,
        done_at: None,
        events: 0,
        slow: std::env::var("SLOW_MS").ok().map(|ms| Duration::from_millis(ms.parse().unwrap())),
    }));
    let ctx = Context {
        version: 0,
        info: p.cast(),
        retain: std::ptr::null(),
        release: std::ptr::null(),
        copy_description: std::ptr::null(),
    };
    let c = CString::new(path).unwrap();
    let (s, arr, stream) = unsafe {
        let s = CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8);
        let arr = CFArrayCreate(std::ptr::null(), &s, 1, &kCFTypeArrayCallBacks);
        let flags = FILE_EVENTS | NO_DEFER;
        let stream = FSEventStreamCreate(std::ptr::null(), callback, &ctx, arr, since, 0.0, flags);
        FSEventStreamScheduleWithRunLoop(stream, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
        assert!(FSEventStreamStart(stream) != 0, "FSEventStreamStart failed");
        (s, arr, stream)
    };
    while (live || unsafe { (*p).done_at.is_none() }) && start.elapsed() < limit {
        unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.1, 0) };
    }
    unsafe {
        FSEventStreamStop(stream);
        FSEventStreamInvalidate(stream);
        FSEventStreamRelease(stream);
        CFRelease(arr);
        CFRelease(s);
    }
    let st = unsafe { Box::from_raw(p) };
    match st.done_at {
        Some(t) => eprintln!("history: {} events, HistoryDone after {t:?}", st.events),
        None => eprintln!("history: {} events, no HistoryDone within {limit:?}", st.events),
    }
}

fn inodes(dir: &str, rounds: usize) {
    // Single create/delete pairs, then batches: free a range of inodes, then allocate again.
    let mut seen = HashSet::new();
    let mut made = 0;
    let mut create = |p: &str| {
        let f = std::fs::File::create(p).unwrap();
        seen.insert(f.metadata().unwrap().ino());
        made += 1;
    };
    for i in 0..rounds {
        let p = format!("{dir}/f{i}");
        create(&p);
        std::fs::remove_file(&p).unwrap();
    }
    for b in 0..rounds / 100 {
        let names: Vec<String> = (0..100).map(|i| format!("{dir}/b{b}_{i}")).collect();
        names.iter().for_each(|p| create(p));
        names.iter().for_each(|p| std::fs::remove_file(p).unwrap());
    }
    let range = seen.iter().min().zip(seen.iter().max());
    println!("inodes: {made} files, {} distinct, range {range:?}", seen.len());
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let arg = |i: usize| a.get(i).unwrap_or_else(|| panic!("{USAGE}"));
    let num = |i: usize| arg(i).parse::<u64>().expect("number");
    match a.get(1).map(String::as_str) {
        Some("now") => println!("{}", unsafe { FSEventsGetCurrentEventId() }),
        Some("uuid") => println!("{}", uuid(arg(2))),
        Some("history") => {
            history(arg(2), num(3), a.get(4).map_or(10.0, |s| s.parse().expect("seconds")))
        }
        Some("purge") => {
            let ok = unsafe { FSEventsPurgeEventsForDeviceUpToEventId(dev(arg(2)), num(3)) };
            println!("purge: {}", if ok != 0 { "ok" } else { "refused" });
        }
        Some("inodes") => inodes(arg(2), num(3) as usize),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
}
