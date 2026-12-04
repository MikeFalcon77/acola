//! Staging on the build host's disk (design.md D13): the build's writes land in files that are
//! unlinked at once, so a session leaves nothing behind, killed or not.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// A session's staging directory below the tree's host directory.
pub fn session_dir(tree_dir: &Path) -> io::Result<PathBuf> {
    let dir = tree_dir.join("staging");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    Ok(dir)
}

/// A new file in `dir` with no name: its content lives while it is open.
pub fn anonymous_file(dir: &Path) -> io::Result<File> {
    let mut r = [0u8; 8];
    random(&mut r);
    loop {
        let path = dir.join(format!("{}.tmp", acola_proto::hex(&r)));
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(f) => {
                fs::remove_file(&path)?;
                return Ok(f);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => r[0] = r[0].wrapping_add(1),
            Err(e) => return Err(e),
        }
    }
}

/// Random bytes; the names only need to differ between concurrent sessions.
pub fn random(buf: &mut [u8]) {
    use std::hash::{BuildHasher, Hasher};
    for chunk in buf.chunks_mut(8) {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        h.write_u32(std::process::id());
        let v = h.finish().to_le_bytes();
        chunk.copy_from_slice(&v[..chunk.len()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek, Write};

    #[test]
    fn anonymous_files_leave_no_name() {
        let d = tempfile::tempdir().unwrap();
        let dir = session_dir(d.path()).unwrap();
        let mut f = anonymous_file(&dir).unwrap();
        f.write_all(b"staged").unwrap();
        f.rewind().unwrap();
        let mut s = String::new();
        f.read_to_string(&mut s).unwrap();
        assert_eq!(s, "staged");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }
}
