//! Linux: `getdents64` + `statx` listings, `openat2` with `RESOLVE_BENEATH`, `renameat2`.

use std::ffi::CString;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};

use acola_proto::Kind;

use super::{RawEntry, Stat, c_name, cvt, kind_of, ns, open_dir_at, openat, valid_name};

const MASK: u32 = libc::STATX_BASIC_STATS | libc::STATX_BTIME | libc::STATX_MNT_ID;

fn statx(dir: BorrowedFd, name: &std::ffi::CStr, flags: libc::c_int) -> io::Result<libc::statx> {
    let mut st = MaybeUninit::<libc::statx>::uninit();
    let flags =
        flags | libc::AT_SYMLINK_NOFOLLOW | libc::AT_NO_AUTOMOUNT | libc::AT_STATX_SYNC_AS_STAT;
    // SAFETY: valid fd, NUL-terminated name and buffer.
    cvt(unsafe { libc::statx(dir.as_raw_fd(), name.as_ptr(), flags, MASK, st.as_mut_ptr()) })?;
    // SAFETY: statx succeeded and filled it.
    Ok(unsafe { st.assume_init() })
}

fn from_statx(st: &libc::statx) -> Stat {
    let mount = if st.stx_mask & libc::STATX_MNT_ID != 0 {
        st.stx_mnt_id
    } else {
        (u64::from(st.stx_dev_major) << 32) | u64::from(st.stx_dev_minor)
    };
    let t = |t: &libc::statx_timestamp| ns(t.tv_sec, i64::from(t.tv_nsec));
    let kind = kind_of(u32::from(st.stx_mode));
    Stat {
        ino: st.stx_ino,
        mount,
        kind,
        mode: u32::from(st.stx_mode) & 0o7777,
        size: st.stx_size,
        mtime: t(&st.stx_mtime),
        ctime: t(&st.stx_ctime),
        nlink: st.stx_nlink,
        birth: (st.stx_mask & libc::STATX_BTIME != 0).then(|| t(&st.stx_btime)),
    }
}

fn mount_root(st: &libc::statx) -> Option<bool> {
    let flag = libc::STATX_ATTR_MOUNT_ROOT as u64;
    (st.stx_attributes_mask & flag != 0).then_some(st.stx_attributes & flag != 0)
}

pub fn fstat(fd: BorrowedFd) -> io::Result<Stat> {
    Ok(from_statx(&statx(fd, c"", libc::AT_EMPTY_PATH)?))
}

/// Attributes of `name` in `dir`, without following a symlink.
pub fn stat_at(dir: BorrowedFd, name: &[u8]) -> io::Result<Stat> {
    Ok(from_statx(&statx(dir, &c_name(name)?, 0)?))
}

static NO_OPENAT2: AtomicBool = AtomicBool::new(false);

/// Opens the directory at `path` below `root`, one valid name per component, following no
/// symlink and crossing no mount.
pub fn open_beneath(root: BorrowedFd, path: &[&[u8]]) -> io::Result<OwnedFd> {
    if path.iter().any(|n| !valid_name(n)) {
        return Err(io::Error::from_raw_os_error(libc::EINVAL));
    }
    if path.is_empty() {
        return openat(root, c".", libc::O_RDONLY | libc::O_DIRECTORY, 0);
    }
    if !NO_OPENAT2.load(Ordering::Relaxed) {
        match openat2(root, &path.join(&b'/')) {
            Err(e) if matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EPERM)) => {
                NO_OPENAT2.store(true, Ordering::Relaxed);
            }
            r => return r,
        }
    }
    open_beneath_walk(root, path)
}

/// Before Linux 5.6: one name at a time, ending on the root's mount.
pub(crate) fn open_beneath_walk(root: BorrowedFd, path: &[&[u8]]) -> io::Result<OwnedFd> {
    let mount = fstat(root)?.mount;
    let mut fd = open_dir_at(root, path[0])?;
    for name in &path[1..] {
        fd = open_dir_at(std::os::fd::AsFd::as_fd(&fd), name)?;
    }
    if fstat(std::os::fd::AsFd::as_fd(&fd))?.mount != mount {
        return Err(io::Error::from_raw_os_error(libc::EXDEV));
    }
    Ok(fd)
}

fn openat2(root: BorrowedFd, path: &[u8]) -> io::Result<OwnedFd> {
    let p = CString::new(path).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    // SAFETY: open_how is plain data; zero is valid for every field.
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) as u64;
    how.resolve = libc::RESOLVE_BENEATH
        | libc::RESOLVE_NO_SYMLINKS
        | libc::RESOLVE_NO_MAGICLINKS
        | libc::RESOLVE_NO_XDEV;
    loop {
        // SAFETY: valid fd, path and open_how of the size passed.
        let fd = unsafe {
            libc::syscall(
                libc::SYS_openat2,
                root.as_raw_fd(),
                p.as_ptr(),
                &raw const how,
                std::mem::size_of::<libc::open_how>(),
            )
        };
        if fd >= 0 {
            // SAFETY: a new descriptor from openat2.
            return Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) });
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

pub fn rename_at(
    old_dir: BorrowedFd,
    old: &[u8],
    new_dir: BorrowedFd,
    new: &[u8],
    flags: u32,
) -> io::Result<()> {
    let (old, new) = (c_name(old)?, c_name(new)?);
    // The raw call: Rust's bundled musl has no renameat2 wrapper.
    // SAFETY: valid fds and names.
    let r = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            old_dir.as_raw_fd(),
            old.as_ptr(),
            new_dir.as_raw_fd(),
            new.as_ptr(),
            flags,
        )
    };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Sets the permission bits of `name` in `dir`; a symlink has none to set.
pub fn set_mode_at(dir: BorrowedFd, name: &[u8], mode: u32) -> io::Result<()> {
    if stat_at(dir, name)?.kind == Kind::Symlink {
        return Ok(());
    }
    let name = c_name(name)?;
    // SAFETY: valid fd and name; the name was checked not to be a symlink just above.
    cvt(unsafe {
        libc::fchmodat(
            dir.as_raw_fd(),
            name.as_ptr(),
            (mode & 0o7777) as libc::mode_t,
            0,
        )
    })?;
    Ok(())
}

/// The file system id of the volume holding `fd` (derived from its UUID on ext4, XFS and Btrfs),
/// or its device where the file system gives none.
pub fn volume_id(fd: BorrowedFd) -> io::Result<[u8; 16]> {
    let mut st = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: valid fd and buffer.
    cvt(unsafe { libc::fstatfs(fd.as_raw_fd(), st.as_mut_ptr()) })?;
    // SAFETY: fstatfs succeeded; fsid_t is 8 bytes of plain data.
    let fsid: [u8; 8] = unsafe { std::mem::transmute(st.assume_init().f_fsid) };
    let mut id = [0u8; 16];
    if fsid != [0; 8] {
        id[..8].copy_from_slice(&fsid);
    } else {
        id[8..].copy_from_slice(&fstat(fd)?.mount.to_ne_bytes());
    }
    Ok(id)
}

/// Lists `dir` with `getdents64` and one `statx` per entry, sorted by name.
pub fn list(dir: BorrowedFd) -> io::Result<Vec<RawEntry>> {
    let parent = fstat(dir)?;
    // A fresh open of the directory, so the listing starts at its first entry.
    let fd = openat(dir, c".", libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
    let mut buf = vec![0u64; 4096];
    let mut out = Vec::new();
    loop {
        // SAFETY: valid fd and buffer of the given length.
        let n = unsafe {
            libc::syscall(
                libc::SYS_getdents64,
                fd.as_raw_fd(),
                buf.as_mut_ptr(),
                buf.len() * 8,
            )
        };
        if n < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if n == 0 {
            break;
        }
        // SAFETY: getdents64 filled `n` bytes.
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), n as usize) };
        let mut off = 0;
        while off < bytes.len() {
            // struct linux_dirent64: u64 ino, i64 off, u16 reclen, u8 type, name.
            let reclen = u16::from_ne_bytes([bytes[off + 16], bytes[off + 17]]) as usize;
            let name_bytes = &bytes[off + 19..off + reclen];
            let end = name_bytes
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(name_bytes.len());
            let name = &name_bytes[..end];
            off += reclen;
            if name == b"." || name == b".." {
                continue;
            }
            let cname = c_name(name)?;
            match statx(dir, &cname, 0) {
                Ok(st) => {
                    let stat = from_statx(&st);
                    let mount_point =
                        mount_root(&st).unwrap_or(false) || stat.mount != parent.mount;
                    out.push(RawEntry {
                        name: name.to_vec(),
                        stat,
                        mount_point,
                    });
                }
                Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {}
                Err(e) => return Err(e),
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// The wire's errno is Linux's.
pub fn to_linux_errno(e: i32) -> u32 {
    e as u32
}
