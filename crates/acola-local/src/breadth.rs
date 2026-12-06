//! Metadata breadth (design.md D12, source 5): from RUN, threads walk the tree breadth-first and
//! push every listing the remote has not had: the working directory's subtree first, then the
//! rest from the root, `.git` internals last. A directory the build asks for puts its
//! subdirectories first. The walk skips the output directories the agent mounts (temporary files
//! are never listed), pauses while requests wait for the I/O threads and stops after a cap of
//! entries pushed.
//!
//! The walk learns what the remote has from the messages themselves: everything sent to the
//! remote goes through [`Breadth::tap`], which notes each listing and each directory found.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use acola_proto::{Kind, LocalMsg, NodeRef};

use crate::node::Tree;
use crate::serve::{Transport, push_dir};

/// Entries pushed before the walk stops (D2: about 10 MB compressed, est.).
pub const CAP: u64 = 1_000_000;
/// Walk threads at most.
pub const MAX_THREADS: usize = 4;
/// How often a paused walk looks again.
const PAUSE: Duration = Duration::from_millis(5);
/// How long a wait for room on the link lasts before the walk looks at its stop flag.
const ROOM_WAIT: Duration = Duration::from_millis(50);

/// `--stats` counters.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    /// Listings the walk pushed.
    pub listings: u64,
    /// Entries of every listing pushed, the walk's and those down to the working directory.
    pub entries: u64,
    /// Times a walk thread paused for waiting requests.
    pub pauses: u64,
}

/// Which queue a directory's subtree goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    /// The working directory's subtree.
    Workdir,
    Rest,
    /// `.git` and below.
    Git,
}

/// Where a directory is: its class, and its node in the tree of named paths, if on one.
#[derive(Debug, Clone, Copy)]
struct Place {
    class: Class,
    mark: Option<usize>,
}

/// A node of the tree of named paths: the working directory and the output directories.
#[derive(Default)]
struct Mark {
    children: HashMap<Box<[u8]>, usize>,
    workdir: bool,
    output: bool,
}

/// The directories to walk.
struct Queue {
    /// Subdirectories of directories the build asked for, the newest first.
    front: VecDeque<NodeRef>,
    workdir: VecDeque<NodeRef>,
    rest: VecDeque<NodeRef>,
    git: VecDeque<NodeRef>,
    /// Each directory queued or done, and whether it is done: the remote has its listing, and
    /// its subdirectories are queued.
    nodes: HashMap<NodeRef, (Place, bool)>,
    /// The tree of named paths; the root is the first.
    marks: Vec<Mark>,
    /// Directories being listed.
    active: usize,
    stats: Stats,
}

impl Queue {
    fn new(root: NodeRef, workdir: &Path, output_dirs: impl IntoIterator<Item = PathBuf>) -> Queue {
        let mut q = Queue {
            front: VecDeque::new(),
            workdir: VecDeque::new(),
            rest: VecDeque::new(),
            git: VecDeque::new(),
            nodes: HashMap::new(),
            marks: vec![Mark::default()],
            active: 0,
            stats: Stats::default(),
        };
        q.mark(workdir).workdir = true;
        for d in output_dirs {
            q.mark(&d).output = true;
        }
        let root_place = Place {
            class: Class::Rest,
            mark: Some(0),
        };
        let class = q.child_class(root_place, None, Some(0));
        q.nodes.insert(
            root,
            (
                Place {
                    class,
                    ..root_place
                },
                false,
            ),
        );
        q
    }

    /// The mark of `path`, added if new.
    fn mark(&mut self, path: &Path) -> &mut Mark {
        let mut at = 0;
        for c in path.components() {
            let name: Box<[u8]> = c.as_os_str().as_bytes().into();
            at = match self.marks[at].children.get(&name) {
                Some(&m) => m,
                None => {
                    self.marks.push(Mark::default());
                    let m = self.marks.len() - 1;
                    self.marks[at].children.insert(name, m);
                    m
                }
            };
        }
        &mut self.marks[at]
    }

    fn child_class(&self, parent: Place, name: Option<&[u8]>, mark: Option<usize>) -> Class {
        if parent.class == Class::Git || name == Some(b".git") {
            Class::Git
        } else if parent.class == Class::Workdir || mark.is_some_and(|m| self.marks[m].workdir) {
            Class::Workdir
        } else {
            Class::Rest
        }
    }

    /// The place of `parent`'s subdirectory `name`; None for an output directory.
    fn child(&self, parent: Place, name: &[u8]) -> Option<Place> {
        let mark = parent
            .mark
            .and_then(|m| self.marks[m].children.get(name).copied());
        if mark.is_some_and(|m| self.marks[m].output) {
            return None;
        }
        Some(Place {
            class: self.child_class(parent, Some(name), mark),
            mark,
        })
    }

    /// Notes that the remote has `dir`'s listing, and queues its subdirectories: at the front for
    /// one the build asked for. True when a directory was queued.
    fn listed(&mut self, dir: NodeRef, subdirs: Vec<(&[u8], NodeRef)>, front: bool) -> bool {
        if let Some((_, done)) = self.nodes.get_mut(&dir) {
            *done = true;
        }
        self.queue(dir, subdirs, front)
    }

    /// Queues the subdirectories of `dir` that are not done, at the front or at the back.
    fn queue(&mut self, dir: NodeRef, mut subdirs: Vec<(&[u8], NodeRef)>, front: bool) -> bool {
        let Some(&(place, _)) = self.nodes.get(&dir) else {
            return false;
        };
        if front {
            // Pushed one by one at the front: reversed, the batch keeps its order there.
            subdirs.reverse();
        }
        let mut queued = false;
        for (name, node) in subdirs {
            match self.nodes.get(&node) {
                Some((_, true)) => continue,
                Some((_, false)) if !front => continue,
                Some(_) => {}
                None => match self.child(place, name) {
                    Some(p) => {
                        self.nodes.insert(node, (p, false));
                    }
                    None => continue,
                },
            }
            queued = true;
            if front {
                self.front.push_front(node);
                continue;
            }
            match self.nodes[&node].0.class {
                Class::Workdir => self.workdir.push_back(node),
                Class::Rest => self.rest.push_back(node),
                Class::Git => self.git.push_back(node),
            }
        }
        queued
    }

    /// The next directory to list; it counts as done from now on.
    fn next(&mut self) -> Option<NodeRef> {
        loop {
            let dir = [
                &mut self.front,
                &mut self.workdir,
                &mut self.rest,
                &mut self.git,
            ]
            .into_iter()
            .find_map(VecDeque::pop_front)?;
            let done = &mut self.nodes.get_mut(&dir).expect("queued").1;
            if !*done {
                *done = true;
                self.active += 1;
                return Some(dir);
            }
        }
    }
}

struct Walk {
    tree: Arc<Tree>,
    cap: u64,
    stop: AtomicBool,
    q: Mutex<Queue>,
    /// Signalled when a directory is queued, a listing ends or the walk stops.
    cv: Condvar,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Walk {
    fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn end(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.cv.notify_all();
    }

    /// One walk thread: lists directories through `out` until none is left or the walk stops.
    fn run(&self, out: &dyn Transport, waiting: &AtomicUsize) {
        while self.room(out) {
            self.pause(waiting);
            let Some(dir) = self.take() else {
                return;
            };
            // A directory removed meanwhile has nothing to push.
            let pushed = push_dir(&self.tree, out, dir).is_ok();
            let mut q = lock(&self.q);
            q.active -= 1;
            q.stats.listings += u64::from(pushed);
            if q.active == 0 {
                self.cv.notify_all();
            }
        }
    }

    /// Waits for room on the link for another listing; false when the walk stops.
    fn room(&self, out: &dyn Transport) -> bool {
        while !self.stopping() {
            match out.push_room(ROOM_WAIT) {
                Ok(true) => return true,
                Ok(false) => {}
                Err(_) => self.end(),
            }
        }
        false
    }

    /// Waits while requests wait for the I/O threads.
    fn pause(&self, waiting: &AtomicUsize) {
        if waiting.load(Ordering::Relaxed) == 0 {
            return;
        }
        lock(&self.q).stats.pauses += 1;
        while waiting.load(Ordering::Relaxed) > 0 && !self.stopping() {
            std::thread::sleep(PAUSE);
        }
    }

    /// The next directory; None once the walk stops, or when every queue is empty and no
    /// listing in progress can add to them.
    fn take(&self) -> Option<NodeRef> {
        let mut q = lock(&self.q);
        loop {
            if self.stopping() {
                return None;
            }
            if let Some(next) = q.next() {
                return Some(next);
            }
            if q.active == 0 {
                // Every listing is sent: the tap need not note any more.
                drop(q);
                self.end();
                return None;
            }
            q = self.cv.wait(q).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Notes what `msg`, just sent, tells the remote.
    fn note(&self, msg: &LocalMsg<'_>) {
        let queued = match msg {
            LocalMsg::Dir(d) => {
                let subdirs = d
                    .entries
                    .iter()
                    .filter(|e| e.attr.kind == Kind::Dir)
                    .map(|e| (e.name, e.node))
                    .collect();
                let mut q = lock(&self.q);
                if d.req.is_none() {
                    q.stats.entries += d.entries.len() as u64;
                    if q.stats.entries >= self.cap {
                        drop(q);
                        self.end();
                        return;
                    }
                }
                q.listed(d.dir, subdirs, d.req.is_some())
            }
            LocalMsg::Entry(e) => match &e.found {
                Some(f) if f.attr.kind == Kind::Dir => {
                    lock(&self.q).queue(e.dir, vec![(e.name, f.node)], true)
                }
                _ => false,
            },
            _ => false,
        };
        if queued {
            self.cv.notify_all();
        }
    }
}

/// A transport that tells the walk what it sends.
struct Tap {
    out: Arc<dyn Transport>,
    walk: Arc<Walk>,
}

impl Transport for Tap {
    fn send(&self, msg: &LocalMsg<'_>) -> io::Result<()> {
        self.out.send(msg)?;
        if !self.walk.stopping() {
            self.walk.note(msg);
        }
        Ok(())
    }

    fn wait_room(&self) -> io::Result<()> {
        self.out.wait_room()
    }

    fn push_room(&self, wait: Duration) -> io::Result<bool> {
        self.out.push_room(wait)
    }
}

/// The breadth walk. Dropping it stops the walk.
pub struct Breadth {
    walk: Arc<Walk>,
    threads: Vec<JoinHandle<()>>,
}

impl Breadth {
    /// A walk of `tree` from `workdir` (relative to the tree root) that never lists
    /// `output_dirs` (relative too) and stops after `cap` entries pushed. It starts with
    /// [`Breadth::start`].
    pub fn new(
        tree: Arc<Tree>,
        workdir: &Path,
        output_dirs: impl IntoIterator<Item = PathBuf>,
        cap: u64,
    ) -> Breadth {
        let q = Queue::new(tree.root(), workdir, output_dirs);
        Breadth {
            walk: Arc::new(Walk {
                tree,
                cap,
                stop: AtomicBool::new(false),
                q: Mutex::new(q),
                cv: Condvar::new(),
            }),
            threads: Vec::new(),
        }
    }

    /// `out` as the walk sees it: every message to the remote goes through it.
    pub fn tap(&self, out: Arc<dyn Transport>) -> Arc<dyn Transport> {
        Arc::new(Tap {
            out,
            walk: self.walk.clone(),
        })
    }

    /// Starts `threads` walk threads (1 to [`MAX_THREADS`]) that push to `out` and pause while
    /// `waiting` is above zero.
    pub fn start(
        &mut self,
        out: Arc<dyn Transport>,
        waiting: Arc<AtomicUsize>,
        threads: usize,
    ) -> io::Result<()> {
        for i in 0..threads.clamp(1, MAX_THREADS) {
            let (tap, waiting, walk) = (self.tap(out.clone()), waiting.clone(), self.walk.clone());
            let t = std::thread::Builder::new()
                .name(format!("acola-breadth-{i}"))
                .spawn(move || walk.run(&*tap, &waiting));
            match t {
                Ok(t) => self.threads.push(t),
                // The threads already started walk on their own.
                Err(_) if i > 0 => break,
                Err(e) => return Err(io::Error::new(e.kind(), format!("starting the walk: {e}"))),
            }
        }
        Ok(())
    }

    /// Waits for the walk to end by itself and returns its counters.
    pub(crate) fn join(&mut self) -> Stats {
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        lock(&self.walk.q).stats
    }

    /// Stops the walk and returns its counters.
    pub fn stop(&mut self) -> Stats {
        self.walk.end();
        self.join()
    }
}

impl Drop for Breadth {
    fn drop(&mut self) {
        self.stop();
    }
}
