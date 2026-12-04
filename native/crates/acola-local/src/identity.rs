//! Tree identity (design.md D24): the tree root rule and the client's tree registry.
//!
//! The registry maps a tree root's (volume id, file id) to the tree id, the tree key and the
//! root's last path. It lives in the client's data directory; nothing is written into the tree.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::apply::hex;
use crate::platform;

/// Files that mark a tree root.
pub const MARKERS: [&str; 2] = [".acola.toml", ".acola-scratch"];

/// The root of the tree `cwd` belongs to: the nearest ancestor with a marker file, else the top
/// of the git work tree, else `cwd` itself.
pub fn tree_root(cwd: &Path) -> PathBuf {
    let has = |dir: &Path, name: &str| fs::symlink_metadata(dir.join(name)).is_ok();
    cwd.ancestors()
        .find(|a| MARKERS.iter().any(|m| has(a, m)))
        .or_else(|| cwd.ancestors().find(|a| has(a, ".git")))
        .unwrap_or(cwd)
        .to_path_buf()
}

/// A tree as the registry knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub id: [u8; 16],
    /// Key of the tree's metadata cache and kept outputs (D11, D25).
    pub key: [u8; 32],
    pub volume: [u8; 16],
    pub file_id: u64,
    /// The root's path when the tree last built.
    pub path: PathBuf,
    /// Seconds since the epoch of the last build.
    pub used: u64,
}

impl TreeEntry {
    pub fn id_hex(&self) -> String {
        hex(&self.id)
    }
}

/// The client's tree registry: a file `trees` in its directory.
pub struct Registry {
    dir: PathBuf,
}

const HEADER: &str = "acola-trees 1";

impl Registry {
    pub fn at(dir: impl Into<PathBuf>) -> Registry {
        Registry { dir: dir.into() }
    }

    /// The client's data directory: `~/Library/Application Support/acola` on macOS,
    /// `$XDG_DATA_HOME/acola` or `~/.local/share/acola` elsewhere.
    pub fn default_dir() -> io::Result<PathBuf> {
        let home = || {
            std::env::var_os("HOME")
                .filter(|h| !h.is_empty())
                .map(PathBuf::from)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))
        };
        if cfg!(target_os = "macos") {
            return Ok(home()?.join("Library/Application Support/acola"));
        }
        match std::env::var_os("XDG_DATA_HOME").filter(|d| Path::new(d).is_absolute()) {
            Some(d) => Ok(PathBuf::from(d).join("acola")),
            None => Ok(home()?.join(".local/share/acola")),
        }
    }

    /// The tree rooted at `root`: its entry, found by (volume id, file id), taken over by path
    /// from an entry whose own root is gone, or new. Records the path and `now`.
    pub fn identify(&self, root: &Path, now: u64) -> io::Result<TreeEntry> {
        let fd = platform::open_root(root)?;
        let volume = platform::volume_id(fd.as_fd())?;
        let file_id = platform::fstat(fd.as_fd())?.ino;
        self.update(|entries| {
            let found = entries
                .iter()
                .position(|e| e.volume == volume && e.file_id == file_id)
                .or_else(|| entries.iter().position(|e| e.path == root && root_gone(e)));
            let i = match found {
                Some(i) => i,
                None => {
                    let mut id = [0u8; 16];
                    let mut key = [0u8; 32];
                    platform::random_bytes(&mut id)?;
                    platform::random_bytes(&mut key)?;
                    entries.push(TreeEntry {
                        id,
                        key,
                        volume,
                        file_id,
                        path: PathBuf::new(),
                        used: 0,
                    });
                    entries.len() - 1
                }
            };
            let e = &mut entries[i];
            (e.volume, e.file_id, e.path, e.used) = (volume, file_id, root.to_path_buf(), now);
            Ok(e.clone())
        })
    }

    /// Removes the entry of the tree rooted at `root`, if there is one.
    pub fn forget(&self, root: &Path) -> io::Result<Option<TreeEntry>> {
        let fd = platform::open_root(root)?;
        let volume = platform::volume_id(fd.as_fd())?;
        let file_id = platform::fstat(fd.as_fd())?.ino;
        self.update(|entries| {
            let i = entries
                .iter()
                .position(|e| e.volume == volume && e.file_id == file_id);
            Ok(i.map(|i| entries.remove(i)))
        })
    }

    pub fn entries(&self) -> io::Result<Vec<TreeEntry>> {
        let _lock = self.lock()?;
        self.load()
    }

    fn lock(&self) -> io::Result<File> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)?;
        let f = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(self.dir.join("trees.lock"))?;
        flock(&f)?;
        Ok(f)
    }

    fn update<T>(&self, f: impl FnOnce(&mut Vec<TreeEntry>) -> io::Result<T>) -> io::Result<T> {
        let _lock = self.lock()?;
        let mut entries = self.load()?;
        let out = f(&mut entries)?;
        self.save(&entries)?;
        Ok(out)
    }

    fn load(&self) -> io::Result<Vec<TreeEntry>> {
        let mut text = String::new();
        match File::open(self.dir.join("trees")) {
            Ok(mut f) => f.read_to_string(&mut text)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut lines = text.lines();
        if lines.next().is_some_and(|h| h != HEADER) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "tree registry: unknown format",
            ));
        }
        lines
            .filter(|l| !l.is_empty())
            .map(|l| {
                parse(l).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("tree registry: bad line {l:?}"),
                    )
                })
            })
            .collect()
    }

    fn save(&self, entries: &[TreeEntry]) -> io::Result<()> {
        let mut text = format!("{HEADER}\n");
        for e in entries {
            text.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\n",
                hex(&e.id),
                hex(&e.volume),
                e.file_id,
                hex(&e.key),
                e.used,
                escape(e.path.as_os_str().as_bytes())
            ));
        }
        let tmp = self.dir.join("trees.tmp");
        let mut f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        fs::rename(tmp, self.dir.join("trees"))
    }
}

fn flock(f: &File) -> io::Result<()> {
    loop {
        // SAFETY: valid fd.
        if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) } == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

/// Whether the entry's root is no longer at its path: the path holds another directory or
/// nothing. A root moved elsewhere on its volume cannot be found by file id without privileges,
/// so it counts as gone too.
fn root_gone(e: &TreeEntry) -> bool {
    let Ok(fd) = platform::open_root(&e.path) else {
        return true;
    };
    let same = platform::volume_id(fd.as_fd()).is_ok_and(|v| v == e.volume)
        && platform::fstat(fd.as_fd()).is_ok_and(|s| s.ino == e.file_id);
    !same
}

fn parse(line: &str) -> Option<TreeEntry> {
    let mut f = line.splitn(6, '\t');
    let id = unhex(f.next()?)?;
    let volume = unhex(f.next()?)?;
    let file_id = f.next()?.parse().ok()?;
    let key = unhex(f.next()?)?;
    let used = f.next()?.parse().ok()?;
    let path = PathBuf::from(std::ffi::OsString::from_vec(unescape(f.next()?)?));
    Some(TreeEntry {
        id,
        key,
        volume,
        file_id,
        path,
        used,
    })
}

fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != 2 * N {
        return None;
    }
    let mut out = [0u8; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// Path bytes as one line: `\` escapes itself, tab, newline and bytes that are not UTF-8.
fn escape(b: &[u8]) -> String {
    let mut out = String::new();
    for chunk in b.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '\t' => out.push_str("\\t"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                c => out.push(c),
            }
        }
        for x in chunk.invalid() {
            out.push_str(&format!("\\x{x:02x}"));
        }
    }
    out
}

fn unescape(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut it = s.bytes();
    while let Some(b) = it.next() {
        if b != b'\\' {
            out.push(b);
            continue;
        }
        match it.next()? {
            b'\\' => out.push(b'\\'),
            b't' => out.push(b'\t'),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b'x' => {
                let h = [it.next()?, it.next()?];
                out.push(u8::from_str_radix(std::str::from_utf8(&h).ok()?, 16).ok()?);
            }
            _ => return None,
        }
    }
    Some(out)
}

#[cfg(test)]
pub(crate) fn escape_round_trip(b: &[u8]) -> Option<Vec<u8>> {
    unescape(&escape(b))
}
