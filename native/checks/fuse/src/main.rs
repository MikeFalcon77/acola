//! Task 1.2: checks the FUSE behaviour design.md D10 relies on, with fuser and no libfuse.
//! Usage: fuse-check MOUNTPOINT [DISPATCH_THREADS [BENCH_SECONDS [+FLAG|-FLAG...]]]
//! FLAG is an InitFlags name such as FUSE_READDIRPLUS_AUTO, added to or removed from D10's set.
//! Run it inside the agent script's namespaces, `unshare --user --map-root-user --mount --pid
//! --fork` (fuser mounts with mount(2)), or outside them (fuser falls back to fusermount3).

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Barrier, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use fuser::{
    Config, Errno, FileAttr, FileHandle, FileType, Filesystem, FopenFlags, Generation, INodeNo,
    InitFlags, KernelConfig, LockOwner, MountOption, OpenFlags, ReplyAttr, ReplyData,
    ReplyDirectory, ReplyDirectoryPlus, ReplyEntry, ReplyOpen, Request,
};

const HOUR: Duration = Duration::from_secs(3600);
const ROOT: u64 = 1;
const F: u64 = 2; // inval inode
const D: u64 = 3; // listing
const S: u64 = 4; // notify store
const T: u64 = 5; // getattr bench, no caching
const BIG: u64 = 6; // read sizes
const QUICK: u64 = 7;
const SLOW: u64 = 8;
const DIR_FIRST: u64 = 1000;
const DIR_N: u64 = 1000;
const V1: &[u8] = b"version-1\n";
const V2: &[u8] = b"version-2\n";
const STORE_LEN: u64 = 8192;
const BIG_LEN: u64 = 8 << 20;
static FILL: [u8; 1 << 20] = [b'r'; 1 << 20];

/// D10's init options, each requested only where the kernel offers it.
const D10_OPTIONS: InitFlags = InitFlags::FUSE_ASYNC_READ
    .union(InitFlags::FUSE_PARALLEL_DIROPS)
    .union(InitFlags::FUSE_ASYNC_DIO)
    .union(InitFlags::FUSE_DO_READDIRPLUS)
    .union(InitFlags::FUSE_CACHE_SYMLINKS)
    .union(InitFlags::FUSE_NO_OPEN_SUPPORT)
    .union(InitFlags::FUSE_NO_OPENDIR_SUPPORT)
    .union(InitFlags::FUSE_MAX_PAGES)
    .union(InitFlags::FUSE_WRITEBACK_CACHE)
    .union(InitFlags::FUSE_SPLICE_READ)
    .union(InitFlags::FUSE_SPLICE_WRITE)
    .union(InitFlags::FUSE_SPLICE_MOVE)
    .union(InitFlags::FUSE_EXPLICIT_INVAL_DATA)
    .union(InitFlags::FUSE_PASSTHROUGH)
    .union(InitFlags::FUSE_OVER_IO_URING);

#[derive(Default)]
struct Counters {
    lookups: Mutex<HashMap<(u64, OsString), u64>>,
    reads: [AtomicU64; 16], // by inode
    max_read: AtomicU64,
    readdir: AtomicU64,
    readdirplus: AtomicU64,
    opens: AtomicU64,
    no_open: AtomicBool,
    no_opendir: AtomicBool,
}

struct Fs {
    c: Arc<Counters>,
    f_content: Arc<Mutex<&'static [u8]>>,
    want: InitFlags,
}

/// What to ask for: the wanted options the kernel offers. D10: no NO_OPEN(DIR)_SUPPORT with
/// passthrough, whose backing file travels in the open reply.
fn request(want: InitFlags, offered: InitFlags) -> InitFlags {
    let ask = want & offered;
    if ask.contains(InitFlags::FUSE_PASSTHROUGH) {
        ask - InitFlags::FUSE_NO_OPEN_SUPPORT - InitFlags::FUSE_NO_OPENDIR_SUPPORT
    } else {
        ask
    }
}

/// What fuser always requests (MAX_PAGES where offered); `add_capabilities` cannot drop them.
const FUSER_DEFAULTS: InitFlags = InitFlags::FUSE_ASYNC_READ
    .union(InitFlags::FUSE_BIG_WRITES)
    .union(InitFlags::FUSE_MAX_PAGES);

/// D10's options changed by `+FLAG` and `-FLAG` arguments.
fn parse_flags(args: &[String]) -> Result<InitFlags, String> {
    let mut want = D10_OPTIONS;
    for a in args {
        let (on, name) = match (a.strip_prefix('+'), a.strip_prefix('-')) {
            (Some(n), _) => (true, n),
            (_, Some(n)) => (false, n),
            _ => return Err(format!("{a:?}: expected +FLAG or -FLAG")),
        };
        let flag = InitFlags::from_name(name).ok_or(format!("{a:?}: unknown flag"))?;
        if !on && FUSER_DEFAULTS.contains(flag) {
            return Err(format!("{a:?}: fuser always requests it"));
        }
        want.set(flag, on);
    }
    Ok(want)
}

fn names(f: InitFlags) -> String {
    f.iter_names().map(|(n, _)| n).collect::<Vec<_>>().join(" ")
}

fn attr(ino: u64, kind: FileType, size: u64) -> FileAttr {
    static IDS: OnceLock<(u32, u32)> = OnceLock::new();
    let (uid, gid) = *IDS.get_or_init(|| unsafe { (libc::getuid(), libc::getgid()) });
    let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    FileAttr {
        ino: INodeNo(ino),
        size,
        blocks: size.div_ceil(512),
        atime: t,
        mtime: t,
        ctime: t,
        crtime: t,
        kind,
        perm: if kind == FileType::Directory {
            0o755
        } else {
            0o644
        },
        nlink: 1,
        uid,
        gid,
        rdev: 0,
        blksize: 4096,
        flags: 0,
    }
}

fn node(ino: u64) -> Option<FileAttr> {
    Some(match ino {
        ROOT | D => attr(ino, FileType::Directory, 0),
        F => attr(ino, FileType::RegularFile, V1.len() as u64),
        S => attr(ino, FileType::RegularFile, STORE_LEN),
        T | QUICK | SLOW => attr(ino, FileType::RegularFile, 0),
        BIG => attr(ino, FileType::RegularFile, BIG_LEN),
        i if (DIR_FIRST..DIR_FIRST + DIR_N).contains(&i) => attr(i, FileType::RegularFile, 1),
        _ => return None,
    })
}

fn ttl(ino: u64) -> Duration {
    if matches!(ino, T | QUICK) {
        Duration::ZERO
    } else {
        HOUR
    }
}

impl Filesystem for Fs {
    fn init(&mut self, _req: &Request, cfg: &mut KernelConfig) -> std::io::Result<()> {
        let offered = cfg.capabilities();
        println!("init: kernel ABI {:?}", cfg.kernel_abi());
        println!("init: kernel offers {}", names(offered));
        let mut ask = request(self.want, offered);
        let refused = cfg
            .add_capabilities(ask)
            .err()
            .unwrap_or(InitFlags::empty());
        if !refused.is_empty() {
            ask -= refused;
            cfg.add_capabilities(ask).expect("the rest");
        }
        self.c
            .no_open
            .store(ask.contains(InitFlags::FUSE_NO_OPEN_SUPPORT), Relaxed);
        self.c
            .no_opendir
            .store(ask.contains(InitFlags::FUSE_NO_OPENDIR_SUPPORT), Relaxed);
        if ask.contains(InitFlags::FUSE_PASSTHROUGH) {
            // the kernel turns passthrough on only with a stacking depth of at least 1
            println!(
                "init: set_max_stack_depth(1): {:?}",
                cfg.set_max_stack_depth(1)
            );
        }
        let defaults = FUSER_DEFAULTS & offered;
        println!("init: requested and accepted: {}", names(ask | defaults));
        println!("init: offered but refused by fuser: {}", names(refused));
        println!("init: not offered, skipped: {}", names(self.want - offered));
        // max_pages = max(max_write, max_readahead) / page size: 1 MiB gives 256
        println!(
            "init: set_max_write(1 MiB): {:?}",
            cfg.set_max_write(1 << 20)
        );
        println!(
            "init: set_max_readahead(1 MiB): {:?}",
            cfg.set_max_readahead(1 << 20)
        );
        println!(
            "init: set_max_background(64): {:?}",
            cfg.set_max_background(64)
        );
        Ok(())
    }

    fn lookup(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
        *self
            .c
            .lookups
            .lock()
            .unwrap()
            .entry((parent.0, name.to_owned()))
            .or_default() += 1;
        let ino = match (parent.0, name.to_str().unwrap_or("")) {
            (ROOT, "f") => F,
            (ROOT, "d") => D,
            (ROOT, "s") => S,
            (ROOT, "t") => T,
            (ROOT, "big") => BIG,
            (ROOT, "quick") => QUICK,
            (ROOT, "slow") => SLOW,
            (ROOT, "missing") => {
                // negative entry: node id 0 with an entry timeout
                let none = attr(0, FileType::RegularFile, 0);
                return reply.entry_with_ttls(&Duration::ZERO, &HOUR, &none, Generation(0));
            }
            (D, n) => match n.strip_prefix('x').and_then(|i| i.parse::<u64>().ok()) {
                Some(i) if i < DIR_N => DIR_FIRST + i,
                _ => return reply.error(Errno::ENOENT),
            },
            _ => return reply.error(Errno::ENOENT),
        };
        let (t, a) = (ttl(ino), node(ino).unwrap());
        if ino == SLOW {
            // deferred reply: answered from another thread while the dispatch loop goes on
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(300));
                reply.entry(&t, &a, Generation(0));
            });
        } else {
            reply.entry(&t, &a, Generation(0));
        }
    }

    fn getattr(&self, _req: &Request, ino: INodeNo, _fh: Option<FileHandle>, reply: ReplyAttr) {
        match node(ino.0) {
            Some(a) => reply.attr(&ttl(ino.0), &a),
            None => reply.error(Errno::ENOENT),
        }
    }

    // with NO_OPEN(DIR)_SUPPORT, ENOSYS makes the kernel stop sending OPEN (OPENDIR)
    fn open(&self, _req: &Request, _ino: INodeNo, _f: OpenFlags, _k: bool, reply: ReplyOpen) {
        self.c.opens.fetch_add(1, Relaxed);
        if self.c.no_open.load(Relaxed) {
            return reply.error(Errno::ENOSYS);
        }
        reply.opened(FileHandle(0), FopenFlags::FOPEN_KEEP_CACHE);
    }

    fn opendir(&self, _req: &Request, _ino: INodeNo, _f: OpenFlags, reply: ReplyOpen) {
        self.c.opens.fetch_add(1, Relaxed);
        if self.c.no_opendir.load(Relaxed) {
            return reply.error(Errno::ENOSYS);
        }
        reply.opened(
            FileHandle(0),
            FopenFlags::FOPEN_KEEP_CACHE | FopenFlags::FOPEN_CACHE_DIR,
        );
    }

    fn read(
        &self,
        _req: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        offset: u64,
        size: u32,
        _flags: OpenFlags,
        _lock: Option<LockOwner>,
        reply: ReplyData,
    ) {
        if let Some(n) = self.c.reads.get(ino.0 as usize) {
            n.fetch_add(1, Relaxed);
        }
        self.c.max_read.fetch_max(size as u64, Relaxed);
        let body: &[u8] = match ino.0 {
            F => self
                .f_content
                .lock()
                .unwrap()
                .get(offset as usize..)
                .unwrap_or(&[]),
            // uniform content: any slice of FILL of the right length
            S | BIG => {
                let left = node(ino.0).unwrap().size.saturating_sub(offset);
                &FILL[..left.min(FILL.len() as u64) as usize]
            }
            _ => &[],
        };
        reply.data(&body[..body.len().min(size as usize)]);
    }

    fn readdir(
        &self,
        _r: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        off: u64,
        mut reply: ReplyDirectory,
    ) {
        self.c.readdir.fetch_add(1, Relaxed);
        if ino.0 == D {
            for i in off..DIR_N {
                if reply.add(
                    INodeNo(DIR_FIRST + i),
                    i + 1,
                    FileType::RegularFile,
                    format!("x{i}"),
                ) {
                    break;
                }
            }
        }
        reply.ok();
    }

    fn readdirplus(
        &self,
        _r: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        off: u64,
        mut reply: ReplyDirectoryPlus,
    ) {
        self.c.readdirplus.fetch_add(1, Relaxed);
        if ino.0 == D {
            let mut a = attr(0, FileType::RegularFile, 1);
            for i in off..DIR_N {
                a.ino = INodeNo(DIR_FIRST + i);
                if reply.add(a.ino, i + 1, format!("x{i}"), &HOUR, &a, Generation(0)) {
                    break;
                }
            }
        }
        reply.ok();
    }
}

fn lookups(c: &Counters, parent: u64, name: &str) -> u64 {
    *c.lookups
        .lock()
        .unwrap()
        .get(&(parent, OsString::from(name)))
        .unwrap_or(&0)
}

fn reads(c: &Counters, ino: u64) -> u64 {
    c.reads[ino as usize].load(Relaxed)
}

static FAILED: AtomicBool = AtomicBool::new(false);

fn verdict(ok: bool) -> &'static str {
    if ok {
        "PASS"
    } else {
        FAILED.store(true, Relaxed);
        "FAIL"
    }
}

/// utime + stime in clock ticks from a /proc/*/stat line.
fn stat_cpu_ticks(stat: &str) -> Option<f64> {
    // fields after "(comm) ": state is [0], utime [11], stime [12]; comm may hold spaces
    let f: Vec<&str> = stat.rsplit_once(") ")?.1.split(' ').collect();
    Some(f.get(11)?.parse::<f64>().ok()? + f.get(12)?.parse::<f64>().ok()?)
}

/// CPU seconds of this process's threads whose name starts with `prefix`.
fn thread_cpu(prefix: &str) -> f64 {
    let tick = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64;
    let mut total = 0.0;
    for e in fs::read_dir("/proc/self/task")
        .into_iter()
        .flatten()
        .flatten()
    {
        let comm = fs::read_to_string(e.path().join("comm")).unwrap_or_default();
        if !comm.starts_with(prefix) {
            continue;
        }
        let stat = fs::read_to_string(e.path().join("stat")).unwrap_or_default();
        total += stat_cpu_ticks(&stat).unwrap_or(0.0) / tick;
    }
    total
}

/// `clients` threads fstat an open file with attribute timeout 0: one GETATTR each.
fn bench(mnt: &Path, clients: usize, secs: u64) {
    let files: Vec<_> = (0..clients)
        .map(|_| fs::File::open(mnt.join("t")).unwrap())
        .collect();
    let stop = AtomicBool::new(false);
    let start = Barrier::new(clients + 1);
    let (ops, dt, cpu) = thread::scope(|s| {
        let handles: Vec<_> = files
            .iter()
            .map(|file| {
                s.spawn(|| {
                    start.wait();
                    let mut n = 0u64;
                    while !stop.load(Relaxed) {
                        file.metadata().unwrap();
                        n += 1;
                    }
                    n
                })
            })
            .collect();
        start.wait();
        let (cpu0, t0) = (thread_cpu("fuser"), Instant::now());
        thread::sleep(Duration::from_secs(secs));
        stop.store(true, Relaxed);
        let (dt, cpu) = (t0.elapsed().as_secs_f64(), thread_cpu("fuser") - cpu0);
        (
            handles.into_iter().map(|h| h.join().unwrap()).sum::<u64>(),
            dt,
            cpu,
        )
    });
    println!(
        "bench: {clients:>3} clients: {:>8.0} GETATTR/s, fuser threads' CPU {:.0}% of one core",
        ops as f64 / dt,
        100.0 * cpu / dt
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mnt = PathBuf::from(
        args.get(1)
            .expect("usage: fuse-check MOUNTPOINT [THREADS [SECS [+FLAG|-FLAG...]]]"),
    );
    let fail = |e: String| -> ! {
        eprintln!("fuse-check: {e}");
        std::process::exit(2)
    };
    let positive = |i: usize, default: u64| match args.get(i).map(|s| s.parse::<u64>()) {
        None => default,
        Some(Ok(n)) if n > 0 => n,
        _ => fail(format!("{:?}: expected a number above 0", args[i])),
    };
    let threads = positive(2, 1) as usize;
    let secs = positive(3, 3);
    let want = parse_flags(args.get(4..).unwrap_or(&[])).unwrap_or_else(|e| fail(e));
    fs::create_dir_all(&mnt).unwrap();

    let c = Arc::new(Counters::default());
    let f_content = Arc::new(Mutex::new(V1));
    let fs_ = Fs {
        c: c.clone(),
        f_content: f_content.clone(),
        want,
    };
    let mut cfg = Config::default();
    cfg.mount_options = vec![MountOption::FSName("rbuild-check".into())];
    cfg.n_threads = Some(threads);
    cfg.clone_fd = threads > 1;
    let t0 = Instant::now();
    let session = fuser::spawn_mount(fs_, &mnt, &cfg).expect("mount");
    // spawn_mount returns after the INIT handshake
    let root_ino = fs::metadata(&mnt).expect("stat root").ino();
    println!(
        "mounted in {:?} (root ino {root_ino}), dispatch threads {threads}",
        t0.elapsed()
    );
    let n = session.notifier();
    let mountinfo = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    if let Some(l) = mountinfo.lines().find(|l| l.contains("rbuild-check")) {
        println!("mountinfo: {l}");
    }

    // 1. negative entries
    for name in ["missing", "missing", "other", "other"] {
        let _ = fs::metadata(mnt.join(name));
    }
    let (missing, other) = (lookups(&c, ROOT, "missing"), lookups(&c, ROOT, "other"));
    println!(
        "{} negative entry (node id 0, entry timeout 1 h) cached: {missing} lookup(s) for 2 stats; plain ENOENT: {other} lookups for 2 stats",
        verdict(missing == 1 && other == 2)
    );
    let negative_cached = missing == 1;

    // 2. notify inval entry, on the cached negative entry (fuser reports the kernel's ENOENT as
    // Ok, so this means something only if check 1 found the entry cached)
    let r = n.inval_entry(INodeNo(ROOT), OsStr::new("missing"));
    let _ = fs::metadata(mnt.join("missing"));
    let missing = lookups(&c, ROOT, "missing");
    println!(
        "{} notify inval entry ({r:?}): lookups after it {missing}",
        verdict(negative_cached && r.is_ok() && missing == 2)
    );

    // 3. deferred reply, with a second lookup in the same directory while it is pending: with one
    // dispatch thread, and PARALLEL_DIROPS for the two lookups in one directory
    let m = mnt.clone();
    let slow = thread::spawn(move || {
        let t = Instant::now();
        fs::metadata(m.join("slow")).unwrap();
        t.elapsed()
    });
    thread::sleep(Duration::from_millis(50));
    let t = Instant::now();
    fs::metadata(mnt.join("quick")).unwrap();
    let quick = t.elapsed();
    let slow = slow.join().unwrap();
    println!(
        "{} deferred reply: slow lookup answered from another thread after {slow:?}; a lookup in the same directory meanwhile took {quick:?}",
        if threads > 1 {
            "SKIP (more than one dispatch thread)"
        } else {
            verdict(slow >= Duration::from_millis(290) && quick < Duration::from_millis(100))
        }
    );

    // 4. notify inval inode: cached v1 survives a server change until invalidated
    let v1 = fs::read(mnt.join("f")).unwrap();
    *f_content.lock().unwrap() = V2;
    let still = fs::read(mnt.join("f")).unwrap();
    let r = n.inval_inode(INodeNo(F), 0, 0);
    let v2 = fs::read(mnt.join("f")).unwrap();
    let show = |v: &[u8]| String::from_utf8_lossy(v).trim().to_string();
    println!(
        "{} notify inval inode ({r:?}): before {:?}, cached {:?}, after {:?}, READs {}",
        verdict(r.is_ok() && v1 == V1 && still == V1 && v2 == V2),
        show(&v1),
        show(&still),
        show(&v2),
        reads(&c, F)
    );

    // 5. notify store: pages pushed for a known inode are read without READ
    fs::metadata(mnt.join("s")).unwrap();
    let r = n.store(INodeNo(S), 0, &[b'S'; STORE_LEN as usize]);
    let got = fs::read(mnt.join("s")).unwrap();
    let pushed = got.iter().all(|&b| b == b'S');
    let s_reads = reads(&c, S);
    println!(
        "{} notify store ({r:?}): read {} bytes, all pushed: {pushed}, READs {s_reads}",
        verdict(r.is_ok() && got.len() == STORE_LEN as usize && pushed && s_reads == 0),
        got.len()
    );

    // 6. readdirplus and the directory cache
    let l1 = fs::read_dir(mnt.join("d")).unwrap().count();
    let (rd, rdp) = (c.readdir.load(Relaxed), c.readdirplus.load(Relaxed));
    let l2 = fs::read_dir(mnt.join("d")).unwrap().count();
    let again = c.readdir.load(Relaxed) + c.readdirplus.load(Relaxed) - rd - rdp;
    for i in 0..DIR_N {
        fs::metadata(mnt.join(format!("d/x{i}"))).unwrap();
    }
    let lk: u64 = c
        .lookups
        .lock()
        .unwrap()
        .iter()
        .filter(|((p, _), _)| *p == D)
        .map(|(_, n)| n)
        .sum();
    println!(
        "{} listing: {l1}/{l2} entries, READDIRPLUS {rdp}, READDIR {rd}, requests for the second listing {again}, lookups for {DIR_N} stats after it {lk}",
        verdict(l1 == DIR_N as usize && l2 == DIR_N as usize && rdp > 0 && again == 0 && lk == 0)
    );

    // 7. request sizes: buffered (readahead), with FADV_SEQUENTIAL (doubles the readahead window)
    // and O_DIRECT (one 8 MiB read, split by max_pages)
    for mode in ["", " with FADV_SEQUENTIAL", " with O_DIRECT"] {
        let _ = n.inval_inode(INodeNo(BIG), 0, 0);
        c.max_read.store(0, Relaxed);
        let reads0 = reads(&c, BIG);
        let mut f = if mode.ends_with("O_DIRECT") {
            use std::os::unix::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECT)
                .open(mnt.join("big"))
                .unwrap()
        } else {
            fs::File::open(mnt.join("big")).unwrap()
        };
        if mode.ends_with("FADV_SEQUENTIAL") {
            use std::os::fd::AsRawFd;
            unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_SEQUENTIAL) };
        }
        let total = f
            .read_to_end(&mut Vec::with_capacity(BIG_LEN as usize))
            .unwrap();
        println!(
            "{} reads{mode}: {total} bytes in {} READs, largest READ {} KiB",
            verdict(total as u64 == BIG_LEN),
            reads(&c, BIG) - reads0,
            c.max_read.load(Relaxed) >> 10
        );
    }

    println!(
        "opens: {} OPEN/OPENDIR requests in all (NO_OPEN_SUPPORT {}, NO_OPENDIR_SUPPORT {})",
        c.opens.load(Relaxed),
        c.no_open.load(Relaxed),
        c.no_opendir.load(Relaxed)
    );

    // 8. dispatch rate
    let ncpu = thread::available_parallelism().map_or(1, |n| n.get());
    for k in [1, 2, 4, 8, 16, 32, 64]
        .into_iter()
        .filter(|&k| k <= 2 * ncpu)
    {
        bench(&mnt, k, secs);
    }

    drop(n);
    // EBUSY here can mean the mount is gone but the connection outlived fuser's wait for it
    match session.umount_and_join() {
        Ok(()) => println!("unmounted"),
        Err(e) => println!("unmount: {e}"),
    }
    if FAILED.load(Relaxed) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn flags_from_arguments() {
        let w = parse_flags(&args(&["+FUSE_READDIRPLUS_AUTO", "-FUSE_ASYNC_DIO"])).unwrap();
        assert!(w.contains(InitFlags::FUSE_READDIRPLUS_AUTO));
        assert!(!w.contains(InitFlags::FUSE_ASYNC_DIO));
        assert!(w.contains(InitFlags::FUSE_ASYNC_READ));
        assert!(parse_flags(&args(&["FUSE_ASYNC_DIO"])).is_err());
        assert!(parse_flags(&args(&[""])).is_err());
        assert!(parse_flags(&args(&["+NOPE"])).is_err());
        assert_eq!(parse_flags(&[]).unwrap(), D10_OPTIONS);
        assert!(parse_flags(&args(&["-FUSE_ASYNC_READ"])).is_err());
    }

    #[test]
    fn no_open_only_without_passthrough() {
        let no_open = InitFlags::FUSE_NO_OPEN_SUPPORT | InitFlags::FUSE_NO_OPENDIR_SUPPORT;
        let without = request(D10_OPTIONS, no_open | InitFlags::FUSE_ASYNC_READ);
        assert_eq!(without, no_open | InitFlags::FUSE_ASYNC_READ);
        let with = request(D10_OPTIONS, no_open | InitFlags::FUSE_PASSTHROUGH);
        assert_eq!(with, InitFlags::FUSE_PASSTHROUGH);
    }

    #[test]
    fn cpu_ticks_from_stat() {
        let line = "42 (fuser bg) S 1 42 42 0 -1 4194560 100 0 0 0 7 5 0 0 20 0 1 0";
        assert_eq!(stat_cpu_ticks(line), Some(12.0));
        assert_eq!(stat_cpu_ticks("42 (x) S 1"), None);
    }
}
