//! Request executor (design.md D9): a pool of threads answering GETDIR, LOOKUP, GETATTR and READ
//! from the tree, each reply handed to the transport as it completes.

use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::FileExt;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use acola_proto::{
    Attr, AttrReply, Data, Dir, Entry, EntryReply, ErrReply, Kind, LocalMsg, NodeAttr, NodeRef,
    RemoteMsg,
};

use crate::node::Tree;
use crate::platform::{self, RawEntry, Stat};

/// Entries per DIR page (D1).
pub const PAGE: usize = 4096;
/// Largest DATA body: files up to this size move whole (D1).
pub const CHUNK: usize = 256 * 1024;
/// Reads or listings retried while the object changes under them.
const ATTEMPTS: usize = 3;

/// Where replies go: the link, or a fake in tests.
pub trait Transport: Send + Sync {
    fn send(&self, msg: &LocalMsg<'_>) -> io::Result<()>;
}

/// A request from the remote, owned so it can wait in the pool's queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    GetDir {
        req: u64,
        dir: NodeRef,
        wanted: Option<Vec<u8>>,
    },
    Lookup {
        req: u64,
        dir: NodeRef,
        name: Vec<u8>,
    },
    GetAttr {
        req: u64,
        node: NodeRef,
    },
    Read {
        req: u64,
        node: NodeRef,
        version: u64,
        offset: u64,
        length: u64,
        whole: bool,
    },
}

impl Request {
    /// The request a message carries, if it is one this executor serves.
    pub fn from_msg(msg: &RemoteMsg<'_>) -> Option<Request> {
        Some(match msg {
            RemoteMsg::GetDir(m) => Request::GetDir {
                req: m.req,
                dir: m.dir,
                wanted: m.wanted.map(<[u8]>::to_vec),
            },
            RemoteMsg::Lookup(m) => Request::Lookup {
                req: m.req,
                dir: m.dir,
                name: m.name.to_vec(),
            },
            RemoteMsg::GetAttr(m) => Request::GetAttr {
                req: m.req,
                node: m.node,
            },
            RemoteMsg::Read(m) => Request::Read {
                req: m.req,
                node: m.node,
                version: m.version,
                offset: m.offset,
                length: m.length,
                whole: m.whole,
            },
            _ => return None,
        })
    }

    fn req(&self) -> u64 {
        match *self {
            Request::GetDir { req, .. }
            | Request::Lookup { req, .. }
            | Request::GetAttr { req, .. }
            | Request::Read { req, .. } => req,
        }
    }
}

/// Answers one request. Errors of the tree go back as ERR; the result is the transport's.
pub fn serve(tree: &Tree, out: &dyn Transport, r: &Request) -> io::Result<()> {
    let result = match r {
        Request::GetDir { req, dir, wanted } => get_dir(tree, out, *req, *dir, wanted.as_deref()),
        Request::Lookup { req, dir, name } => lookup(tree, out, *req, *dir, name),
        Request::GetAttr { req, node } => get_attr(tree, out, *req, *node),
        Request::Read {
            req,
            node,
            version: _,
            offset,
            length,
            whole,
        } => read(tree, out, *req, *node, *offset, *length, *whole),
    };
    match result {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => out.send(&LocalMsg::Err(ErrReply {
            req: r.req(),
            errno: platform::linux_errno(&e),
        })),
        Err(e) => Err(e),
    }
}

/// Outer: the transport's error. Inner: the tree's, for an ERR reply.
type Served = io::Result<io::Result<()>>;

fn attr<'a>(st: &Stat, target: &'a [u8]) -> Attr<'a> {
    Attr {
        kind: st.kind,
        mode: st.mode,
        size: st.size,
        mtime: st.mtime,
        ctime: st.ctime,
        nlink: st.nlink,
        birth: st.birth,
        target,
    }
}

/// A listed entry with what DIR needs: its NodeRef, attributes as shown and symlink target.
struct Listed {
    name: Vec<u8>,
    node: NodeRef,
    stat: Stat,
    target: Vec<u8>,
}

fn listed(tree: &Tree, dir: NodeRef, fd: BorrowedFd, e: RawEntry) -> io::Result<Listed> {
    let node = tree.learn(dir, &e)?;
    let stat = tree.mount_point(node).unwrap_or(e.stat);
    let target = if stat.kind == Kind::Symlink {
        platform::read_link_at(fd, &e.name).unwrap_or_default()
    } else {
        Vec::new()
    };
    Ok(Listed {
        name: e.name,
        node,
        stat,
        target,
    })
}

macro_rules! tri {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(e) => return Ok(Err(e)),
        }
    };
}

fn get_dir(
    tree: &Tree,
    out: &dyn Transport,
    req: u64,
    dir: NodeRef,
    wanted: Option<&[u8]>,
) -> Served {
    if let Some(st) = tree.mount_point(dir) {
        let msg = Dir {
            req: Some(req),
            dir,
            version: st.version(),
            page: 0,
            last: true,
            entries: Vec::new(),
        };
        return out.send(&LocalMsg::Dir(msg)).map(Ok);
    }
    let fd = tri!(tree.open_dir(dir));
    let (version, raw) = tri!(consistent(fd.as_fd(), || platform::list(fd.as_fd())));
    let mut entries = Vec::with_capacity(raw.len());
    for e in raw {
        entries.push(tri!(listed(tree, dir, fd.as_fd(), e)));
    }
    let pages = entries.len().div_ceil(PAGE).max(1);
    // The page holding the wanted name goes first (D1); entries are sorted by name.
    let first = wanted.map_or(0, |w| {
        match entries.binary_search_by(|e| e.name.as_slice().cmp(w)) {
            Ok(i) | Err(i) => (i / PAGE).min(pages - 1),
        }
    });
    for page in std::iter::once(first).chain((0..pages).filter(|&p| p != first)) {
        let slice =
            &entries[(page * PAGE).min(entries.len())..((page + 1) * PAGE).min(entries.len())];
        let msg = Dir {
            req: Some(req),
            dir,
            version,
            page: page as u32,
            last: page == pages - 1,
            entries: slice
                .iter()
                .map(|e| Entry {
                    name: &e.name,
                    node: e.node,
                    attr: attr(&e.stat, &e.target),
                })
                .collect(),
        };
        out.send(&LocalMsg::Dir(msg))?;
    }
    Ok(Ok(()))
}

/// Runs `f` until the directory's version is the same before and after it.
fn consistent<T>(fd: BorrowedFd, mut f: impl FnMut() -> io::Result<T>) -> io::Result<(u64, T)> {
    for _ in 0..ATTEMPTS {
        let before = platform::fstat(fd)?.version();
        let value = f()?;
        if platform::fstat(fd)?.version() == before {
            return Ok((before, value));
        }
    }
    Err(io::Error::from_raw_os_error(libc::EAGAIN))
}

fn lookup(tree: &Tree, out: &dyn Transport, req: u64, dir: NodeRef, name: &[u8]) -> Served {
    if !platform::valid_name(name) {
        return Ok(Err(io::Error::from_raw_os_error(libc::EINVAL)));
    }
    let reply = |found: Option<NodeAttr>| {
        out.send(&LocalMsg::Entry(EntryReply {
            req,
            dir,
            name,
            found,
        }))
    };
    if tree.mount_point(dir).is_some() {
        return reply(None).map(Ok);
    }
    let fd = tri!(tree.open_dir(dir));
    let stat = match platform::stat_at(fd.as_fd(), name) {
        Ok(st) => st,
        Err(e) if e.raw_os_error() == Some(libc::ENOENT) => return reply(None).map(Ok),
        Err(e) => return Ok(Err(e)),
    };
    let mount_point = stat.mount != tree.mount();
    let e = tri!(listed(
        tree,
        dir,
        fd.as_fd(),
        RawEntry {
            name: name.to_vec(),
            stat,
            mount_point
        }
    ));
    reply(Some(NodeAttr {
        node: e.node,
        attr: attr(&e.stat, &e.target),
    }))
    .map(Ok)
}

fn get_attr(tree: &Tree, out: &dyn Transport, req: u64, node: NodeRef) -> Served {
    let (stat, target) = if node == tree.root() || tree.mount_point(node).is_some() {
        (tri!(tree.stat(node)), Vec::new())
    } else {
        let l = tri!(tree.locate(node));
        let target = if l.stat.kind == Kind::Symlink {
            tri!(platform::read_link_at(l.dir.as_fd(), &l.name))
        } else {
            Vec::new()
        };
        (l.stat, target)
    };
    out.send(&LocalMsg::Attr(AttrReply {
        req,
        node,
        attr: attr(&stat, &target),
    }))
    .map(Ok)
}

/// Sends the file's bytes in `[offset, offset + length)`, or all of them with `whole`, as DATA
/// frames of at most [`CHUNK`] bytes. The version sent is the one the bytes were read at, which
/// differs from READ's when the file changed: the remote compares the two.
fn read(
    tree: &Tree,
    out: &dyn Transport,
    req: u64,
    node: NodeRef,
    offset: u64,
    length: u64,
    whole: bool,
) -> Served {
    if node == tree.root() || tree.mount_point(node).is_some() {
        return Ok(Err(io::Error::from_raw_os_error(libc::EISDIR)));
    }
    let l = tri!(tree.locate(node));
    let file = match l.stat.kind {
        Kind::File => tri!(platform::open_read_at(l.dir.as_fd(), &l.name)),
        Kind::Dir => return Ok(Err(io::Error::from_raw_os_error(libc::EISDIR))),
        _ => return Ok(Err(io::Error::from_raw_os_error(libc::EINVAL))),
    };
    let mut result = None;
    for _ in 0..ATTEMPTS {
        let before = tri!(platform::fstat(file.as_fd()));
        tri!(tree.check(node, &before));
        if before.kind != Kind::File {
            return Ok(Err(io::Error::from_raw_os_error(libc::EINVAL)));
        }
        let (start, end) = if whole {
            (0, before.size)
        } else {
            (
                offset.min(before.size),
                offset.saturating_add(length).min(before.size),
            )
        };
        let mut buf = vec![0u8; (end - start) as usize];
        tri!(file.read_exact_at(&mut buf, start));
        let after = tri!(platform::fstat(file.as_fd()));
        if after.version() == before.version() && after.size == before.size {
            result = Some((before, start, buf));
            break;
        }
    }
    let Some((st, start, buf)) = result else {
        return Ok(Err(io::Error::from_raw_os_error(libc::EAGAIN)));
    };
    let end = start + buf.len() as u64;
    let mut pieces = buf.chunks(CHUNK).peekable();
    if pieces.peek().is_none() {
        let msg = Data {
            req: Some(req),
            node,
            version: st.version(),
            offset: start,
            eof: true,
            raw: false,
            bytes: &[],
        };
        return out.send(&LocalMsg::Data(msg)).map(Ok);
    }
    let mut at = start;
    for piece in pieces {
        let next = at + piece.len() as u64;
        let msg = Data {
            req: Some(req),
            node,
            version: st.version(),
            offset: at,
            eof: next == st.size && next == end,
            raw: false,
            bytes: piece,
        };
        out.send(&LocalMsg::Data(msg))?;
        at = next;
    }
    Ok(Ok(()))
}

/// A pool of threads serving requests in parallel (D9: 2 × cores by default).
pub struct Pool {
    tx: Option<Sender<Request>>,
    threads: Vec<JoinHandle<()>>,
}

impl Pool {
    pub fn default_threads() -> usize {
        2 * std::thread::available_parallelism().map_or(1, |n| n.get())
    }

    pub fn new(tree: Arc<Tree>, out: Arc<dyn Transport>, threads: usize) -> Pool {
        let (tx, rx) = channel::<Request>();
        let rx = Arc::new(Mutex::new(rx));
        let threads = (0..threads.max(1))
            .map(|i| {
                let (tree, out, rx) = (tree.clone(), out.clone(), rx.clone());
                std::thread::Builder::new()
                    .name(format!("acola-io-{i}"))
                    .spawn(move || worker(&tree, &*out, &rx))
                    .expect("spawn I/O thread")
            })
            .collect();
        Pool {
            tx: Some(tx),
            threads,
        }
    }

    pub fn submit(&self, r: Request) {
        if let Some(tx) = &self.tx {
            // Workers only stop when the pool is dropped.
            let _ = tx.send(r);
        }
    }

    /// Serves what is queued, then stops the threads.
    pub fn finish(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        self.tx = None;
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.stop();
    }
}

fn worker(tree: &Tree, out: &dyn Transport, rx: &Mutex<Receiver<Request>>) {
    loop {
        let next = rx.lock().unwrap().recv();
        let Ok(r) = next else { return };
        // A failed send means the link is gone; the session ends through it, not here.
        let _ = serve(tree, out, &r);
    }
}
