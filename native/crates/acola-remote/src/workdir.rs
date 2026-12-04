//! The build host's per-tree directories (design.md D24): `~/.acola/work/<tree id>/` holds the
//! mount point `src`, scratch directories, the metadata cache and kept outputs between sessions.
//! A tree unused for [`MAX_AGE`] is removed when the agent starts; `acola --forget` removes one
//! at once.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Host state of a tree unused this long is removed (default).
pub const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);

/// The file whose modification time is the tree's last use.
const USED: &str = "used";

/// `~/.acola/work`.
pub fn work_root(home: &Path) -> PathBuf {
    home.join(".acola/work")
}

pub fn tree_dir(work_root: &Path, id: &[u8; 16]) -> PathBuf {
    work_root.join(hex(id))
}

/// Creates the tree's directory if needed and marks it used now.
pub fn open_tree(work_root: &Path, id: &[u8; 16]) -> io::Result<PathBuf> {
    let dir = tree_dir(work_root, id);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let used = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(USED))?;
    used.set_modified(SystemTime::now())?;
    Ok(dir)
}

/// Removes the trees last used before `now - max_age`; returns their ids.
pub fn expire(work_root: &Path, now: SystemTime, max_age: Duration) -> io::Result<Vec<String>> {
    let mut removed = Vec::new();
    let entries = match fs::read_dir(work_root) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(removed),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_tree_id(&name) || !entry.file_type()?.is_dir() {
            continue;
        }
        let dir = entry.path();
        let used = fs::metadata(dir.join(USED))
            .or_else(|_| fs::metadata(&dir))?
            .modified()?;
        if now.duration_since(used).is_ok_and(|age| age > max_age) {
            remove_tree(&dir)?;
            removed.push(name);
        }
    }
    Ok(removed)
}

/// Removes one tree's host state; false if there was none.
pub fn forget(work_root: &Path, id: &[u8; 16]) -> io::Result<bool> {
    let dir = tree_dir(work_root, id);
    match fs::symlink_metadata(&dir) {
        Ok(_) => remove_tree(&dir).map(|()| true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn is_tree_id(name: &str) -> bool {
    name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Removes `dir` and everything below it on its own file system: it follows no symlink and
/// never descends into a mount (a session's `src` still mounted), which it leaves in place and
/// reports as busy.
fn remove_tree(dir: &Path) -> io::Result<()> {
    let dev = fs::symlink_metadata(dir)?.dev();
    let mut busy = false;
    remove_below(dir, dev, &mut busy)?;
    if busy {
        return Err(io::Error::new(
            io::ErrorKind::ResourceBusy,
            format!("{}: a mount is inside", dir.display()),
        ));
    }
    fs::remove_dir(dir)
}

fn remove_below(dir: &Path, dev: u64, busy: &mut bool) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let md = fs::symlink_metadata(&path)?;
        if md.dev() != dev {
            *busy = true;
        } else if md.is_dir() {
            remove_below(&path, dev, busy)?;
            if !*busy {
                fs::remove_dir(&path)?;
            }
        } else {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trees_expire_and_are_forgotten() {
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("keep"), "x").unwrap();
        let root = work_root(home.path());
        let (old, new) = ([1u8; 16], [2u8; 16]);
        let old_dir = open_tree(&root, &old).unwrap();
        let new_dir = open_tree(&root, &new).unwrap();
        assert_eq!(old_dir, root.join("01".repeat(16)));
        fs::create_dir_all(old_dir.join("scratch/target")).unwrap();
        fs::write(old_dir.join("scratch/target/x.o"), "obj").unwrap();
        std::os::unix::fs::symlink(outside.path(), old_dir.join("scratch/link")).unwrap();
        fs::create_dir(root.join("not-a-tree")).unwrap();

        let now = SystemTime::now();
        fs::File::options()
            .write(true)
            .open(old_dir.join(USED))
            .unwrap()
            .set_modified(now - MAX_AGE - Duration::from_secs(60))
            .unwrap();
        assert_eq!(expire(&root, now, MAX_AGE).unwrap(), ["01".repeat(16)]);
        assert!(!old_dir.exists() && new_dir.exists() && root.join("not-a-tree").exists());
        // A symlink inside is removed, not followed.
        assert!(outside.path().join("keep").exists());

        // Using a tree again keeps it.
        open_tree(&root, &new).unwrap();
        assert!(
            expire(&root, now + MAX_AGE - Duration::from_secs(60), MAX_AGE)
                .unwrap()
                .is_empty()
        );

        assert!(forget(&root, &new).unwrap());
        assert!(!forget(&root, &new).unwrap());
        assert!(!new_dir.exists());
    }

    #[test]
    fn no_work_root_is_nothing_to_expire() {
        let home = tempfile::tempdir().unwrap();
        assert!(
            expire(&work_root(home.path()), SystemTime::now(), MAX_AGE)
                .unwrap()
                .is_empty()
        );
    }
}
