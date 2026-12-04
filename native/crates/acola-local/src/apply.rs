//! Result applier (design.md D13): the remote's journal applied to the tree in order, file
//! content written to a temporary name and renamed into place, so an output is whole or absent.
//!
//! A file waits for its content without holding up the journal: the applier keeps the file's
//! names, mode and times as later operations change them, and renames the content into place
//! once the last byte arrives. Operations that cannot be applied are collected for APPLIED and
//! for exit 70.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::sync::Arc;

use acola_proto::{Applied, AppliedOutput, ApplyError, LocalMsg, NodeRef, RemoteMsg};

use crate::node::Tree;
use crate::platform::{self, RawEntry, rename_flags};
use crate::serve::Transport;

/// A journal operation (U3), owned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Create {
        seq: u64,
        parent: NodeRef,
        name: Vec<u8>,
        object: NodeRef,
        mode: u32,
    },
    Mkdir {
        seq: u64,
        parent: NodeRef,
        name: Vec<u8>,
        object: NodeRef,
        mode: u32,
    },
    Symlink {
        seq: u64,
        parent: NodeRef,
        name: Vec<u8>,
        object: NodeRef,
        target: Vec<u8>,
    },
    Link {
        seq: u64,
        parent: NodeRef,
        name: Vec<u8>,
        object: NodeRef,
    },
    Unlink {
        seq: u64,
        parent: NodeRef,
        name: Vec<u8>,
    },
    Rmdir {
        seq: u64,
        parent: NodeRef,
        name: Vec<u8>,
    },
    Rename {
        seq: u64,
        parent: NodeRef,
        name: Vec<u8>,
        new_parent: NodeRef,
        new_name: Vec<u8>,
        flags: u32,
    },
    SetAttr {
        seq: u64,
        object: NodeRef,
        mode: Option<u32>,
        size: Option<u64>,
        atime: Option<i64>,
        mtime: Option<i64>,
    },
    CloseWrite {
        seq: u64,
        object: NodeRef,
        content: u64,
        size: u64,
    },
}

impl Op {
    /// The journal operation a message carries.
    pub fn from_msg(msg: &RemoteMsg<'_>) -> Option<Op> {
        Some(match msg {
            RemoteMsg::Create(m) => Op::Create {
                seq: m.seq,
                parent: m.parent,
                name: m.name.to_vec(),
                object: m.object,
                mode: m.mode,
            },
            RemoteMsg::Mkdir(m) => Op::Mkdir {
                seq: m.seq,
                parent: m.parent,
                name: m.name.to_vec(),
                object: m.object,
                mode: m.mode,
            },
            RemoteMsg::Symlink(m) => Op::Symlink {
                seq: m.seq,
                parent: m.parent,
                name: m.name.to_vec(),
                object: m.object,
                target: m.target.to_vec(),
            },
            RemoteMsg::Link(m) => Op::Link {
                seq: m.seq,
                parent: m.parent,
                name: m.name.to_vec(),
                object: m.object,
            },
            RemoteMsg::Unlink(m) => Op::Unlink {
                seq: m.seq,
                parent: m.parent,
                name: m.name.to_vec(),
            },
            RemoteMsg::Rmdir(m) => Op::Rmdir {
                seq: m.seq,
                parent: m.parent,
                name: m.name.to_vec(),
            },
            RemoteMsg::Rename(m) => Op::Rename {
                seq: m.seq,
                parent: m.parent,
                name: m.name.to_vec(),
                new_parent: m.new_parent,
                new_name: m.new_name.to_vec(),
                flags: m.flags,
            },
            RemoteMsg::SetAttr(m) => Op::SetAttr {
                seq: m.seq,
                object: m.object,
                mode: m.mode,
                size: m.size,
                atime: m.atime,
                mtime: m.mtime,
            },
            RemoteMsg::CloseWrite(m) => Op::CloseWrite {
                seq: m.seq,
                object: m.object,
                content: m.content,
                size: m.size,
            },
            _ => return None,
        })
    }

    pub fn seq(&self) -> u64 {
        match *self {
            Op::Create { seq, .. }
            | Op::Mkdir { seq, .. }
            | Op::Symlink { seq, .. }
            | Op::Link { seq, .. }
            | Op::Unlink { seq, .. }
            | Op::Rmdir { seq, .. }
            | Op::Rename { seq, .. }
            | Op::SetAttr { seq, .. }
            | Op::CloseWrite { seq, .. } => seq,
        }
    }
}

/// An operation that could not be applied: exit 70 lists them (D13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub seq: u64,
    /// Linux errno.
    pub errno: u32,
    /// The paths involved and what went wrong.
    pub detail: String,
}

/// What APPLIED reports.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub seq: u64,
    pub errors: Vec<Failure>,
    pub outputs: Vec<AppliedOutput>,
}

impl Report {
    pub fn send(&self, out: &dyn Transport) -> io::Result<()> {
        let errors = self
            .errors
            .iter()
            .map(|f| ApplyError {
                seq: f.seq,
                errno: f.errno,
                detail: f.detail.as_bytes(),
            })
            .collect();
        out.send(&LocalMsg::Applied(Applied {
            seq: self.seq,
            errors,
            outputs: self.outputs.clone(),
        }))
    }
}

type Name = (NodeRef, Box<[u8]>);

/// A file whose content has not been put in place yet.
struct Pending {
    /// Where the content goes first, then further hard links. Parents are local NodeRefs.
    names: Vec<Name>,
    /// The first name holds an object on disk that the content replaces.
    replaces: bool,
    mode: Option<u32>,
    /// CLOSE_WRITE's content id, size and sequence number.
    content: Option<(u64, u64, u64)>,
    truncate: Option<u64>,
    atime: Option<i64>,
    mtime: Option<i64>,
}

/// Content arriving in WDATA, in a temporary file.
struct Upload {
    file: File,
    dir: OwnedFd,
    name: Box<[u8]>,
    received: u64,
}

/// What a remote id stands for once its operation was applied.
#[derive(Clone, Copy)]
enum Object {
    Local(NodeRef),
    Failed,
}

/// An operation that did not apply: reported, or skipped because an earlier failure was.
enum Fail {
    Skip,
    Err(u32, String),
}

impl Fail {
    fn io(e: &io::Error, what: String) -> Fail {
        Fail::Err(platform::linux_errno(e), format!("{what}: {e}"))
    }
}

type Step = Result<(), Fail>;

pub struct Applier {
    tree: Arc<Tree>,
    next_seq: u64,
    queued: BTreeMap<u64, Op>,
    objects: HashMap<NodeRef, Object>,
    pending: HashMap<NodeRef, Pending>,
    by_name: HashMap<Name, NodeRef>,
    uploads: HashMap<u64, Upload>,
    /// Content of files removed before it arrived: its WDATA is dropped.
    dropped: HashSet<u64>,
    report: Report,
    failures: Vec<Failure>,
}

impl Applier {
    /// The journal's first sequence number is 1.
    pub fn new(tree: Arc<Tree>) -> Applier {
        Applier {
            tree,
            next_seq: 1,
            queued: BTreeMap::new(),
            objects: HashMap::new(),
            pending: HashMap::new(),
            by_name: HashMap::new(),
            uploads: HashMap::new(),
            dropped: HashSet::new(),
            report: Report::default(),
            failures: Vec::new(),
        }
    }

    /// Takes a journal operation; operations apply in sequence order.
    pub fn journal(&mut self, op: Op) {
        if op.seq() < self.next_seq {
            return;
        }
        self.queued.insert(op.seq(), op);
        while let Some(op) = self.queued.remove(&self.next_seq) {
            self.next_seq += 1;
            let seq = op.seq();
            match self.apply(op) {
                Ok(()) | Err(Fail::Skip) => {}
                Err(Fail::Err(errno, detail)) => self.fail(seq, errno, detail),
            }
        }
    }

    /// Takes WDATA: `bytes` at `offset` of content `content`.
    pub fn data(&mut self, content: u64, offset: u64, bytes: &[u8]) {
        if self.dropped.contains(&content) {
            return;
        }
        if !self.uploads.contains_key(&content) {
            let dir = self
                .owner(content)
                .and_then(|o| self.pending[&o].names.first().map(|n| n.0));
            match self.temp(dir, content) {
                Ok(u) => {
                    self.uploads.insert(content, u);
                }
                Err(e) => {
                    let seq = self
                        .owner(content)
                        .and_then(|o| self.pending[&o].content)
                        .map_or(0, |c| c.2);
                    self.dropped.insert(content);
                    self.fail(
                        seq,
                        platform::linux_errno(&e),
                        format!("temporary file for upload: {e}"),
                    );
                    return;
                }
            }
        }
        let up = self.uploads.get_mut(&content).unwrap();
        if let Err(e) = up.file.write_all_at(bytes, offset) {
            let (seq, errno) = (
                self.owner(content)
                    .and_then(|o| self.pending[&o].content)
                    .map_or(0, |c| c.2),
                platform::linux_errno(&e),
            );
            self.discard(content);
            self.dropped.insert(content);
            self.fail(seq, errno, format!("writing upload: {e}"));
            return;
        }
        up.received += bytes.len() as u64;
        if let Some(obj) = self.owner(content) {
            self.try_place(obj);
        }
    }

    /// What APPLIED should say now; errors and outputs are reported once.
    pub fn report(&mut self) -> Report {
        let waiting = self
            .pending
            .values()
            .filter_map(|p| p.content.map(|c| c.2))
            .min();
        let done = self.next_seq - 1;
        let seq = waiting.map_or(done, |s| done.min(s - 1));
        Report {
            seq,
            errors: std::mem::take(&mut self.report.errors),
            outputs: std::mem::take(&mut self.report.outputs),
        }
    }

    /// Every failure so far.
    pub fn failures(&self) -> &[Failure] {
        &self.failures
    }

    /// Ends the session: content that never arrived is a failure; temporary files go.
    pub fn finish(&mut self) -> &[Failure] {
        let waiting: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(&o, p)| p.content.map(|c| (o, c)))
            .collect();
        for (obj, (content, _, seq)) in waiting {
            let path = self.pending[&obj]
                .names
                .first()
                .map(|(d, n)| self.tree.display_in(*d, n))
                .unwrap_or_default();
            self.fail(seq, 5, format!("{path}: content never arrived"));
            self.drop_file(obj);
            self.discard(content);
        }
        for content in self.uploads.keys().copied().collect::<Vec<_>>() {
            self.discard(content);
        }
        &self.failures
    }

    fn fail(&mut self, seq: u64, errno: u32, detail: String) {
        let f = Failure { seq, errno, detail };
        self.report.errors.push(f.clone());
        self.failures.push(f);
    }

    fn owner(&self, content: u64) -> Option<NodeRef> {
        self.pending
            .iter()
            .find(|(_, p)| p.content.is_some_and(|c| c.0 == content))
            .map(|(&o, _)| o)
    }

    /// A temporary file in `dir`, or the root while the target is not known yet.
    fn temp(&self, dir: Option<NodeRef>, content: u64) -> io::Result<Upload> {
        let dir = match dir {
            Some(d) => self.tree.open_dir(d)?,
            None => self.tree.open_dir(self.tree.root())?,
        };
        loop {
            let mut r = [0u8; 6];
            platform::random_bytes(&mut r)?;
            let name = format!(".acola-{content:x}-{}.tmp", hex(&r))
                .into_bytes()
                .into_boxed_slice();
            match platform::create_excl_at(dir.as_fd(), &name, 0o600) {
                Ok(file) => {
                    return Ok(Upload {
                        file,
                        dir,
                        name,
                        received: 0,
                    });
                }
                Err(e) if e.raw_os_error() == Some(libc::EEXIST) => continue,
                Err(e) => return Err(e),
            }
        }
    }

    fn discard(&mut self, content: u64) {
        if let Some(up) = self.uploads.remove(&content) {
            let _ = platform::unlink_at(up.dir.as_fd(), &up.name, false);
        }
    }

    /// The local NodeRef of a directory named in the journal.
    fn local(&self, node: NodeRef) -> Result<NodeRef, Fail> {
        if !node.is_remote() {
            return Ok(node);
        }
        match self.objects.get(&node) {
            Some(Object::Local(n)) => Ok(*n),
            Some(Object::Failed) => Err(Fail::Skip),
            None => Err(Fail::Err(116, format!("unknown object {:x}", node.0))),
        }
    }

    fn dir(&self, node: NodeRef) -> Result<OwnedFd, Fail> {
        self.tree
            .open_dir(node)
            .map_err(|e| Fail::io(&e, self.tree.display(node)))
    }

    fn apply(&mut self, op: Op) -> Step {
        match op {
            Op::Create {
                parent,
                name,
                object,
                mode,
                ..
            } => {
                let parent = self
                    .local(parent)
                    .inspect_err(|_| self.mark_failed(object))?;
                self.drop_name(&(parent, name.clone().into()));
                self.add_pending(
                    object,
                    Pending {
                        names: vec![(parent, name.into())],
                        replaces: false,
                        mode: Some(mode),
                        content: None,
                        truncate: None,
                        atime: None,
                        mtime: None,
                    },
                );
                Ok(())
            }
            Op::Mkdir {
                parent,
                name,
                object,
                mode,
                ..
            } => self.make(parent, &name, object, |d, n| {
                platform::mkdir_at(d, n, 0o700)?;
                platform::set_mode_at(d, n, mode)
            }),
            Op::Symlink {
                parent,
                name,
                object,
                target,
                ..
            } => self.make(parent, &name, object, |d, n| {
                platform::symlink_at(&target, d, n)
            }),
            Op::Link {
                parent,
                name,
                object,
                ..
            } => self.link(parent, name, object),
            Op::Unlink { parent, name, .. } => self.remove(parent, &name, false),
            Op::Rmdir { parent, name, .. } => self.remove(parent, &name, true),
            Op::Rename {
                parent,
                name,
                new_parent,
                new_name,
                flags,
                ..
            } => self.rename(parent, &name, new_parent, &new_name, flags),
            Op::SetAttr {
                object,
                mode,
                size,
                atime,
                mtime,
                ..
            } => self.set_attr(object, mode, size, atime, mtime),
            Op::CloseWrite {
                seq,
                object,
                content,
                size,
            } => self.close_write(seq, object, content, size),
        }
    }

    fn mark_failed(&mut self, object: NodeRef) {
        if object.is_remote() {
            self.objects.insert(object, Object::Failed);
        }
    }

    fn add_pending(&mut self, object: NodeRef, p: Pending) {
        for n in &p.names {
            self.by_name.insert(n.clone(), object);
        }
        self.pending.insert(object, p);
    }

    /// MKDIR and SYMLINK: made at once, nothing to wait for.
    fn make(
        &mut self,
        parent: NodeRef,
        name: &[u8],
        object: NodeRef,
        f: impl FnOnce(std::os::fd::BorrowedFd, &[u8]) -> io::Result<()>,
    ) -> Step {
        let result = (|| {
            let parent = self.local(parent)?;
            let dir = self.dir(parent)?;
            if let Err(e) = f(dir.as_fd(), name) {
                return Err(self.exists_error(&e, parent, dir.as_fd(), name));
            }
            let stat = platform::stat_at(dir.as_fd(), name)
                .map_err(|e| Fail::io(&e, self.tree.display_in(parent, name)))?;
            let node = self.learn(parent, name, stat)?;
            Ok(node)
        })();
        match result {
            Ok(node) => {
                self.objects.insert(object, Object::Local(node));
                Ok(())
            }
            Err(f) => {
                self.mark_failed(object);
                Err(f)
            }
        }
    }

    fn learn(&self, parent: NodeRef, name: &[u8], stat: platform::Stat) -> Result<NodeRef, Fail> {
        let e = RawEntry {
            name: name.to_vec(),
            stat,
            mount_point: false,
        };
        self.tree
            .learn(parent, &e)
            .map_err(|err| Fail::io(&err, self.tree.display_in(parent, name)))
    }

    /// The failure for an EEXIST: a case collision names both paths (D13).
    fn exists_error(
        &self,
        e: &io::Error,
        parent: NodeRef,
        dir: std::os::fd::BorrowedFd,
        name: &[u8],
    ) -> Fail {
        let path = self.tree.display_in(parent, name);
        if e.raw_os_error() == Some(libc::EEXIST)
            && let Some(other) = case_twin(dir, name)
        {
            let other = self.tree.display_in(parent, &other);
            return Fail::Err(
                17,
                format!("{path} and {other}: names that differ only in case"),
            );
        }
        Fail::io(e, path)
    }

    fn link(&mut self, parent: NodeRef, name: Vec<u8>, object: NodeRef) -> Step {
        let parent = self.local(parent)?;
        let key: Name = (parent, name.into());
        if let Some(p) = self.pending.get_mut(&object) {
            p.names.push(key.clone());
            self.by_name.insert(key, object);
            return Ok(());
        }
        let obj = self.local(object)?;
        let l = self
            .tree
            .locate(obj)
            .map_err(|e| Fail::io(&e, self.tree.display(obj)))?;
        let dir = self.dir(parent)?;
        if let Err(e) = platform::link_at(l.dir.as_fd(), &l.name, dir.as_fd(), &key.1) {
            return Err(self.exists_error(&e, parent, dir.as_fd(), &key.1));
        }
        self.learn(parent, &key.1, l.stat).map(drop)
    }

    /// Removes one name from a pending file; without names it is gone, content and all.
    fn drop_name(&mut self, key: &Name) -> Option<(NodeRef, bool)> {
        let obj = self.by_name.remove(key)?;
        let p = self.pending.get_mut(&obj)?;
        let first = p.names.first() == Some(key);
        let on_disk = first && p.replaces;
        p.names.retain(|n| n != key);
        if first {
            p.replaces = false;
        }
        if p.names.is_empty() {
            self.drop_file(obj);
        }
        Some((obj, on_disk))
    }

    fn drop_file(&mut self, obj: NodeRef) {
        if let Some(p) = self.pending.remove(&obj) {
            for n in &p.names {
                self.by_name.remove(n);
            }
            if let Some((content, ..)) = p.content {
                self.discard(content);
                self.dropped.insert(content);
            }
            if obj.is_remote() {
                self.objects.remove(&obj);
            }
        }
    }

    fn remove(&mut self, parent: NodeRef, name: &[u8], is_dir: bool) -> Step {
        let parent = self.local(parent)?;
        let key: Name = (parent, name.into());
        if let Some((_, on_disk)) = self.drop_name(&key)
            && !on_disk
        {
            return Ok(());
        }
        let dir = self.dir(parent)?;
        let path = || self.tree.display_in(parent, name);
        let stat = platform::stat_at(dir.as_fd(), name).map_err(|e| Fail::io(&e, path()))?;
        platform::unlink_at(dir.as_fd(), name, is_dir).map_err(|e| Fail::io(&e, path()))?;
        self.tree.unlearn(NodeRef(stat.ino), parent, name);
        Ok(())
    }

    fn rename(
        &mut self,
        parent: NodeRef,
        name: &[u8],
        new_parent: NodeRef,
        new_name: &[u8],
        flags: u32,
    ) -> Step {
        let (parent, new_parent) = (self.local(parent)?, self.local(new_parent)?);
        let (from, to): (Name, Name) = ((parent, name.into()), (new_parent, new_name.into()));
        let to_path = self.tree.display_in(new_parent, new_name);
        let exchange = flags & rename_flags::EXCHANGE != 0;
        let source = self.by_name.get(&from).copied();
        if exchange && (source.is_some() || self.by_name.contains_key(&to)) {
            return Err(Fail::Err(
                95,
                format!("{}: exchange with a file still uploading", to_path),
            ));
        }
        let new_dir = self.dir(new_parent)?;
        // What is on disk at the target, and whether it is the same object under another case.
        let target = match platform::stat_at(new_dir.as_fd(), new_name) {
            Ok(st) => Some(st),
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => None,
            Err(e) => return Err(Fail::io(&e, to_path.clone())),
        };
        let source_on_disk =
            source.is_none_or(|o| self.pending[&o].names[0] == from && self.pending[&o].replaces);
        let source_ino = if source_on_disk {
            let dir = self.dir(parent)?;
            Some(
                platform::stat_at(dir.as_fd(), name)
                    .map_err(|e| Fail::io(&e, self.tree.display_in(parent, name)))?
                    .ino,
            )
        } else {
            None
        };
        if let Some(t) = &target
            && Some(t.ino) != source_ino
            && let Some(other) = case_twin(new_dir.as_fd(), new_name)
        {
            let other = self.tree.display_in(new_parent, &other);
            return Err(Fail::Err(
                17,
                format!("{} and {other}: names that differ only in case", to_path),
            ));
        }
        if !exchange && from != to {
            self.drop_name(&to);
        }
        if source_on_disk {
            let dir = self.dir(parent)?;
            platform::rename_at(dir.as_fd(), name, new_dir.as_fd(), new_name, flags)
                .map_err(|e| Fail::io(&e, to_path.clone()))?;
            let ino = source_ino.unwrap();
            self.tree.unlearn(NodeRef(ino), parent, name);
            if let Ok(st) = platform::stat_at(new_dir.as_fd(), new_name) {
                let _ = self.learn(new_parent, new_name, st);
            }
            if exchange && let Some(t) = &target {
                self.tree.unlearn(NodeRef(t.ino), new_parent, new_name);
                if let Ok(st) = platform::stat_at(self.dir(parent)?.as_fd(), name) {
                    let _ = self.learn(parent, name, st);
                }
            }
        }
        if let Some(obj) = source {
            self.by_name.remove(&from);
            let p = self.pending.get_mut(&obj).unwrap();
            let first = p.names[0] == from;
            for n in p.names.iter_mut().filter(|n| **n == from) {
                *n = to.clone();
            }
            if first && !source_on_disk {
                if target.is_some() && flags & rename_flags::NOREPLACE != 0 {
                    return Err(Fail::Err(17, format!("{}: exists", to_path)));
                }
                p.replaces = target.is_some();
            }
            self.by_name.insert(to, obj);
        }
        Ok(())
    }

    fn set_attr(
        &mut self,
        object: NodeRef,
        mode: Option<u32>,
        size: Option<u64>,
        atime: Option<i64>,
        mtime: Option<i64>,
    ) -> Step {
        if let Some(p) = self.pending.get_mut(&object) {
            p.mode = mode.or(p.mode);
            p.truncate = size.or(p.truncate);
            p.atime = atime.or(p.atime);
            p.mtime = mtime.or(p.mtime);
            return Ok(());
        }
        let obj = self.local(object)?;
        let l = self
            .tree
            .locate(obj)
            .map_err(|e| Fail::io(&e, self.tree.display(obj)))?;
        let path = || self.tree.display(obj);
        if let Some(size) = size {
            platform::open_write_at(l.dir.as_fd(), &l.name)
                .and_then(|f| f.set_len(size))
                .map_err(|e| Fail::io(&e, path()))?;
        }
        if let Some(mode) = mode {
            platform::set_mode_at(l.dir.as_fd(), &l.name, mode)
                .map_err(|e| Fail::io(&e, path()))?;
        }
        if atime.is_some() || mtime.is_some() {
            platform::set_times_at(l.dir.as_fd(), &l.name, atime, mtime)
                .map_err(|e| Fail::io(&e, path()))?;
        }
        Ok(())
    }

    fn close_write(&mut self, seq: u64, object: NodeRef, content: u64, size: u64) -> Step {
        if !self.pending.contains_key(&object) {
            // A file already on disk: its content replaces what is there.
            let obj = self.local(object)?;
            let l = self
                .tree
                .locate(obj)
                .map_err(|e| Fail::io(&e, self.tree.display(obj)))?;
            self.add_pending(
                object,
                Pending {
                    names: vec![(l.parent, l.name)],
                    replaces: true,
                    mode: Some(l.stat.mode),
                    content: None,
                    truncate: None,
                    atime: None,
                    mtime: None,
                },
            );
        }
        let p = self.pending.get_mut(&object).unwrap();
        let old = p.content.replace((content, size, seq));
        p.truncate = None;
        p.atime = None;
        p.mtime = None;
        if let Some((old, ..)) = old
            && old != content
        {
            self.discard(old);
            self.dropped.insert(old);
        }
        self.try_place(object);
        Ok(())
    }

    /// Puts a pending file in place once all its content is there.
    fn try_place(&mut self, obj: NodeRef) {
        let Some(p) = self.pending.get(&obj) else {
            return;
        };
        let Some((content, size, seq)) = p.content else {
            return;
        };
        if self.uploads.get(&content).map_or(0, |u| u.received) < size {
            return;
        }
        let p = self.pending.remove(&obj).unwrap();
        for n in &p.names {
            self.by_name.remove(n);
        }
        match self.place(&p, content) {
            Ok(node) => {
                if obj.is_remote() {
                    self.objects.insert(obj, Object::Local(node));
                }
            }
            Err(f) => {
                self.mark_failed(obj);
                if let Fail::Err(errno, detail) = f {
                    self.fail(seq, errno, detail);
                }
            }
        }
    }

    fn place(&mut self, p: &Pending, content: u64) -> Result<NodeRef, Fail> {
        let (parent, name) = p.names[0].clone();
        let up = match self.uploads.remove(&content) {
            Some(up) => up,
            None => self
                .temp(Some(parent), content)
                .map_err(|e| Fail::io(&e, self.tree.display_in(parent, &name)))?,
        };
        let placed = self.place_upload(p, &up, parent, &name);
        if placed.is_err() {
            let _ = platform::unlink_at(up.dir.as_fd(), &up.name, false);
        }
        let stat = placed?;
        self.report.outputs.push(AppliedOutput {
            content,
            node: NodeRef(stat.ino),
            version: stat.version(),
        });
        let node = self.learn(parent, &name, stat)?;
        for (lp, ln) in &p.names[1..] {
            let result = self.dir(*lp).and_then(|ldir| {
                let dir = self.dir(parent)?;
                platform::link_at(dir.as_fd(), &name, ldir.as_fd(), ln)
                    .map_err(|e| self.exists_error(&e, *lp, ldir.as_fd(), ln))?;
                let st = platform::stat_at(ldir.as_fd(), ln)
                    .map_err(|e| Fail::io(&e, self.tree.display_in(*lp, ln)))?;
                self.learn(*lp, ln, st)
            });
            if let Err(Fail::Err(errno, detail)) = result {
                self.fail(p.content.map_or(0, |c| c.2), errno, detail);
            }
        }
        Ok(node)
    }

    /// Sets the temporary file's size, mode and times, then renames it into place.
    fn place_upload(
        &self,
        p: &Pending,
        up: &Upload,
        parent: NodeRef,
        name: &[u8],
    ) -> Result<platform::Stat, Fail> {
        let path = || self.tree.display_in(parent, name);
        let f = &up.file;
        if let Some(size) = p.truncate {
            f.set_len(size).map_err(|e| Fail::io(&e, path()))?;
        }
        if let Some(mode) = p.mode {
            platform::set_mode(f, mode).map_err(|e| Fail::io(&e, path()))?;
        }
        if p.atime.is_some() || p.mtime.is_some() {
            platform::set_times(f, p.atime, p.mtime).map_err(|e| Fail::io(&e, path()))?;
        }
        let dir = self.dir(parent)?;
        let flags = if p.replaces {
            0
        } else {
            rename_flags::NOREPLACE
        };
        if let Err(e) = platform::rename_at(up.dir.as_fd(), &up.name, dir.as_fd(), name, flags) {
            return Err(self.exists_error(&e, parent, dir.as_fd(), name));
        }
        platform::fstat(f.as_fd()).map_err(|e| Fail::io(&e, path()))
    }
}

impl Drop for Applier {
    fn drop(&mut self) {
        for content in self.uploads.keys().copied().collect::<Vec<_>>() {
            self.discard(content);
        }
    }
}

/// The name of another entry of `dir` that is the object `name` finds: on a case-insensitive
/// volume, `Out.txt` for `out.txt`. None if `name` itself is listed, or nothing is there.
fn case_twin(dir: std::os::fd::BorrowedFd, name: &[u8]) -> Option<Vec<u8>> {
    let st = platform::stat_at(dir, name).ok()?;
    let entries = platform::list(dir).ok()?;
    if entries.iter().any(|e| e.name == name) {
        return None;
    }
    entries
        .into_iter()
        .find(|e| e.stat.ino == st.ino)
        .map(|e| e.name)
}

pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
