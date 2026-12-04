//! The node table: NodeRef ↔ path within the tree (design.md D3, D22).
//!
//! A NodeRef is the object's file id. The table remembers each object's names (parent NodeRef and
//! name) as listings and lookups reveal them, and resolves a NodeRef by opening its parent
//! directories below the root one name at a time, following no link and crossing no mount, then
//! checking the object's (file id, birth time). Mount points get ids of their own and show as
//! empty directories.

use std::collections::HashMap;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;
use std::sync::RwLock;

use acola_proto::{Kind, NodeRef};

use crate::platform::{self, RawEntry, Stat};

/// Ids of mount points: bit 62, below the remote ids' bit 63.
const MOUNT_BIT: u64 = 1 << 62;
/// Names remembered per hard-linked file.
const MAX_LINKS: usize = 4;
/// Deepest path resolved.
const MAX_DEPTH: usize = 4096;

fn err(code: i32) -> io::Error {
    io::Error::from_raw_os_error(code)
}

#[derive(Debug, Clone)]
struct Link {
    parent: NodeRef,
    name: Box<[u8]>,
}

#[derive(Debug, Clone)]
struct Node {
    /// Most recent first; one for a directory.
    links: Vec<Link>,
    birth: Option<i64>,
    /// Set for a mount point: the attributes it shows.
    mount: Option<Stat>,
}

#[derive(Default)]
struct Nodes {
    map: HashMap<NodeRef, Node>,
    mounts: HashMap<(NodeRef, Box<[u8]>), NodeRef>,
}

/// The local tree: its root and the node table.
pub struct Tree {
    root: OwnedFd,
    root_stat: Stat,
    nodes: RwLock<Nodes>,
}

/// An object found by its NodeRef: its parent directory, its name there and its attributes.
pub struct Located {
    pub parent: NodeRef,
    pub dir: OwnedFd,
    pub name: Box<[u8]>,
    pub stat: Stat,
}

impl Tree {
    /// Opens the tree rooted at `path`.
    pub fn open(path: &Path) -> io::Result<Tree> {
        let root = platform::open_root(path)?;
        let root_stat = platform::fstat(root.as_fd())?;
        if root_stat.ino & (MOUNT_BIT | NodeRef::REMOTE) != 0 {
            return Err(err(libc::EOVERFLOW));
        }
        Ok(Tree {
            root,
            root_stat,
            nodes: RwLock::default(),
        })
    }

    pub fn root(&self) -> NodeRef {
        NodeRef(self.root_stat.ino)
    }

    pub fn root_fd(&self) -> BorrowedFd<'_> {
        self.root.as_fd()
    }

    /// The mount the tree is on.
    pub fn mount(&self) -> u64 {
        self.root_stat.mount
    }

    /// Records an entry of directory `parent` and returns its NodeRef.
    pub fn learn(&self, parent: NodeRef, e: &RawEntry) -> io::Result<NodeRef> {
        let mut nodes = self.nodes.write().unwrap();
        if e.mount_point || e.stat.mount != self.root_stat.mount {
            let key = (parent, Box::from(&e.name[..]));
            let next = MOUNT_BIT | (nodes.mounts.len() as u64 + 1);
            let id = *nodes.mounts.entry(key).or_insert(NodeRef(next));
            let mut stat = e.stat.clone();
            stat.ino = id.0;
            let link = Link {
                parent,
                name: Box::from(&e.name[..]),
            };
            nodes.map.insert(
                id,
                Node {
                    links: vec![link],
                    birth: None,
                    mount: Some(stat),
                },
            );
            return Ok(id);
        }
        if e.stat.ino & (MOUNT_BIT | NodeRef::REMOTE) != 0 {
            return Err(err(libc::EOVERFLOW));
        }
        let id = NodeRef(e.stat.ino);
        if id == self.root() {
            return Ok(id);
        }
        let link = Link {
            parent,
            name: Box::from(&e.name[..]),
        };
        let node = nodes.map.entry(id).or_insert_with(|| Node {
            links: Vec::new(),
            birth: e.stat.birth,
            mount: None,
        });
        if node.birth != e.stat.birth {
            // The file id was reused: a new object.
            node.links.clear();
            node.birth = e.stat.birth;
        }
        node.links
            .retain(|l| l.parent != link.parent || l.name != link.name);
        if e.stat.kind == Kind::Dir {
            node.links.clear();
        }
        node.links.insert(0, link);
        node.links.truncate(MAX_LINKS);
        Ok(id)
    }

    /// Forgets that `name` in `parent` names `node`, after an unlink or a rename.
    pub fn unlearn(&self, node: NodeRef, parent: NodeRef, name: &[u8]) {
        let mut nodes = self.nodes.write().unwrap();
        if let Some(n) = nodes.map.get_mut(&node) {
            n.links.retain(|l| l.parent != parent || &*l.name != name);
        }
    }

    /// The attributes a mount point shows: an empty, read-only directory.
    pub fn mount_point(&self, node: NodeRef) -> Option<Stat> {
        if node.0 & MOUNT_BIT == 0 || node.is_remote() {
            return None;
        }
        let nodes = self.nodes.read().unwrap();
        let mut st = nodes.map.get(&node)?.mount.clone()?;
        st.kind = Kind::Dir;
        st.mode = 0o555;
        st.size = 0;
        st.nlink = 2;
        Some(st)
    }

    /// The names from the root to `node`, through each object's most recent name.
    fn path(&self, node: NodeRef) -> io::Result<Vec<Box<[u8]>>> {
        let nodes = self.nodes.read().unwrap();
        let mut path = Vec::new();
        let mut cur = node;
        while cur != self.root() {
            let n = nodes.map.get(&cur).ok_or_else(|| err(libc::ESTALE))?;
            let link = n.links.first().ok_or_else(|| err(libc::ENOENT))?;
            if n.mount.is_some() && cur != node || path.len() >= MAX_DEPTH {
                return Err(err(libc::ENOENT));
            }
            path.push(link.name.clone());
            cur = link.parent;
        }
        path.reverse();
        Ok(path)
    }

    fn links(&self, node: NodeRef) -> io::Result<(Vec<Link>, Option<i64>)> {
        let nodes = self.nodes.read().unwrap();
        let n = nodes.map.get(&node).ok_or_else(|| err(libc::ESTALE))?;
        if n.mount.is_some() {
            return Err(err(libc::EXDEV));
        }
        Ok((n.links.clone(), n.birth))
    }

    /// The path of `node` relative to the root, for messages; `?` for an unknown one.
    pub fn display(&self, node: NodeRef) -> String {
        match self.path(node) {
            Ok(p) if p.is_empty() => ".".into(),
            Ok(p) => String::from_utf8_lossy(&p.join(&b'/')).into_owned(),
            Err(_) => format!("?{:x}", node.0),
        }
    }

    /// The path of `name` in directory `dir`, for messages.
    pub fn display_in(&self, dir: NodeRef, name: &[u8]) -> String {
        let name = String::from_utf8_lossy(name);
        match self.display(dir) {
            d if d == "." => name.into_owned(),
            d => format!("{d}/{name}"),
        }
    }

    /// Opens a directory of the tree below the root.
    fn open_path(&self, path: &[Box<[u8]>]) -> io::Result<OwnedFd> {
        let names: Vec<&[u8]> = path.iter().map(|n| &n[..]).collect();
        let fd = platform::open_beneath(self.root.as_fd(), &names)?;
        if platform::fstat(fd.as_fd())?.mount != self.root_stat.mount {
            return Err(err(libc::EXDEV));
        }
        Ok(fd)
    }

    /// Opens the directory `node`.
    pub fn open_dir(&self, node: NodeRef) -> io::Result<OwnedFd> {
        if node == self.root() {
            return self.open_path(&[]);
        }
        let (links, birth) = self.links(node)?;
        let mut last = err(libc::ENOENT);
        for link in &links {
            let mut path = match self.path(link.parent) {
                Ok(p) => p,
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            path.push(link.name.clone());
            match self.open_path(&path) {
                Ok(fd) => {
                    let st = platform::fstat(fd.as_fd())?;
                    check(node, birth, &st)?;
                    return Ok(fd);
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Finds `node` (not the root): its parent directory, name and attributes.
    pub fn locate(&self, node: NodeRef) -> io::Result<Located> {
        if node == self.root() {
            return Err(err(libc::EINVAL));
        }
        let (links, birth) = self.links(node)?;
        let mut last = err(libc::ENOENT);
        for link in links {
            let found = self.open_dir(link.parent).and_then(|dir| {
                let stat = platform::stat_at(dir.as_fd(), &link.name)?;
                check(node, birth, &stat)?;
                Ok(Located {
                    parent: link.parent,
                    dir,
                    name: link.name.clone(),
                    stat,
                })
            });
            match found {
                Ok(l) => return Ok(l),
                Err(e) => {
                    if e.raw_os_error() == Some(libc::ENOENT) {
                        self.unlearn(node, link.parent, &link.name);
                    }
                    last = e;
                }
            }
        }
        Err(last)
    }

    /// The attributes of `node`.
    pub fn stat(&self, node: NodeRef) -> io::Result<Stat> {
        if node == self.root() {
            return platform::fstat(self.root.as_fd());
        }
        if let Some(st) = self.mount_point(node) {
            return Ok(st);
        }
        Ok(self.locate(node)?.stat)
    }

    /// Checks that an open object is `node`.
    pub fn check(&self, node: NodeRef, stat: &Stat) -> io::Result<()> {
        let birth = if node == self.root() {
            self.root_stat.birth
        } else {
            self.links(node)?.1
        };
        check(node, birth, stat)
    }
}

/// (file id, birth time) identity (D3): a reused file id is another object.
fn check(node: NodeRef, birth: Option<i64>, st: &Stat) -> io::Result<()> {
    let same_birth = match (birth, st.birth) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };
    if st.ino != node.0 || !same_birth {
        return Err(err(libc::ESTALE));
    }
    Ok(())
}
