//! Local platform layer (design.md D22): file ids, bulk listings, opens that follow no links, and
//! the file operations the applier needs. The rest of the crate calls only this module.

use std::ffi::{CStr, CString};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};

use acola_proto::Kind;

#[cfg(target_os = "linux")]
pub(crate) mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

/// What the layer reports about one object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stat {
    /// File id (D3).
    pub ino: u64,
    /// The mount the object is on: the mount id on Linux, the device on macOS.
    pub mount: u64,
    pub kind: Kind,
    /// Permission bits.
    pub mode: u32,
    pub size: u64,
    /// Nanoseconds since the epoch.
    pub mtime: i64,
    pub ctime: i64,
    pub nlink: u32,
    pub birth: Option<i64>,
}

impl Stat {
    /// The version of the object (D3): its change time.
    pub fn version(&self) -> u64 {
        self.ctime as u64
    }
}

/// One entry of a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawEntry {
    pub name: Vec<u8>,
    pub stat: Stat,
    /// Another file system is mounted here (D3).
    pub mount_point: bool,
}

/// Whether `name` is a single component: not empty, `.` or `..`, and without `/` or NUL.
pub fn valid_name(name: &[u8]) -> bool {
    !name.is_empty()
        && name != b"."
        && name != b".."
        && name.len() <= 255
        && !name.iter().any(|&b| b == b'/' || b == 0)
}

/// `name` as a C string, refusing anything but a single component.
pub fn c_name(name: &[u8]) -> io::Result<CString> {
    if !valid_name(name) {
        return Err(io::Error::from_raw_os_error(libc::EINVAL));
    }
    CString::new(name).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))
}

pub(crate) fn cvt(ret: libc::c_int) -> io::Result<libc::c_int> {
    if ret == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(ret)
    }
}

/// The kind in `st_mode`; the format bits are the same on macOS and Linux.
pub(crate) fn kind_of(mode: u32) -> Kind {
    match mode & 0o170000 {
        0o040000 => Kind::Dir,
        0o120000 => Kind::Symlink,
        0o010000 => Kind::Fifo,
        0o140000 => Kind::Socket,
        0o020000 => Kind::CharDevice,
        0o060000 => Kind::BlockDevice,
        _ => Kind::File,
    }
}

pub(crate) fn ns(sec: i64, nsec: i64) -> i64 {
    sec.saturating_mul(1_000_000_000).saturating_add(nsec)
}

fn openat(
    dir: BorrowedFd,
    name: &CStr,
    flags: libc::c_int,
    mode: libc::c_uint,
) -> io::Result<OwnedFd> {
    loop {
        // SAFETY: valid fd and NUL-terminated name; the result is a new descriptor we own.
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                name.as_ptr(),
                flags | libc::O_CLOEXEC,
                mode,
            )
        };
        if fd >= 0 {
            // SAFETY: `fd` was just returned by openat.
            return Ok(unsafe { OwnedFd::from_raw_fd(fd) });
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

/// Opens the directory `name` in `dir`, refusing a symlink.
pub fn open_dir_at(dir: BorrowedFd, name: &[u8]) -> io::Result<OwnedFd> {
    let name = c_name(name)?;
    openat(
        dir,
        &name,
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW,
        0,
    )
}

/// Opens a directory by path, following links: only for the tree root.
pub fn open_root(path: &std::path::Path) -> io::Result<OwnedFd> {
    use std::os::unix::ffi::OsStrExt;
    let p = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    // SAFETY: NUL-terminated path.
    let fd = cvt(unsafe {
        libc::open(
            p.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    })?;
    // SAFETY: `fd` was just returned by open.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Opens `name` in `dir` for reading, refusing a symlink; never blocks on a FIFO or device.
pub fn open_read_at(dir: BorrowedFd, name: &[u8]) -> io::Result<File> {
    let name = c_name(name)?;
    let fd = openat(
        dir,
        &name,
        libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY,
        0,
    )?;
    Ok(File::from(fd))
}

/// Opens `name` in `dir` for writing, refusing a symlink.
pub fn open_write_at(dir: BorrowedFd, name: &[u8]) -> io::Result<File> {
    let name = c_name(name)?;
    let fd = openat(
        dir,
        &name,
        libc::O_WRONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY,
        0,
    )?;
    Ok(File::from(fd))
}

/// Creates `name` in `dir`, failing if it exists.
pub fn create_excl_at(dir: BorrowedFd, name: &[u8], mode: u32) -> io::Result<File> {
    let name = c_name(name)?;
    let flags = libc::O_RDWR | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW;
    let fd = openat(dir, &name, flags, mode as libc::c_uint)?;
    Ok(File::from(fd))
}

/// The target of the symlink `name` in `dir`.
pub fn read_link_at(dir: BorrowedFd, name: &[u8]) -> io::Result<Vec<u8>> {
    let name = c_name(name)?;
    let mut buf = vec![0u8; 256];
    loop {
        // SAFETY: valid fd, name and buffer of the given length.
        let n = unsafe {
            libc::readlinkat(
                dir.as_raw_fd(),
                name.as_ptr(),
                buf.as_mut_ptr().cast(),
                buf.len(),
            )
        };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        let n = n as usize;
        if n < buf.len() {
            buf.truncate(n);
            return Ok(buf);
        }
        buf.resize(buf.len() * 2, 0);
    }
}

pub fn mkdir_at(dir: BorrowedFd, name: &[u8], mode: u32) -> io::Result<()> {
    let name = c_name(name)?;
    // SAFETY: valid fd and name.
    cvt(unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), mode as libc::mode_t) })?;
    Ok(())
}

pub fn symlink_at(target: &[u8], dir: BorrowedFd, name: &[u8]) -> io::Result<()> {
    let name = c_name(name)?;
    let target = CString::new(target).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    // SAFETY: valid fd and NUL-terminated strings.
    cvt(unsafe { libc::symlinkat(target.as_ptr(), dir.as_raw_fd(), name.as_ptr()) })?;
    Ok(())
}

/// A hard link `new` to `old`; a symlink is linked itself, not followed.
pub fn link_at(old_dir: BorrowedFd, old: &[u8], new_dir: BorrowedFd, new: &[u8]) -> io::Result<()> {
    let (old, new) = (c_name(old)?, c_name(new)?);
    // SAFETY: valid fds and names; flags 0 does not follow symlinks.
    cvt(unsafe {
        libc::linkat(
            old_dir.as_raw_fd(),
            old.as_ptr(),
            new_dir.as_raw_fd(),
            new.as_ptr(),
            0,
        )
    })?;
    Ok(())
}

/// Removes `name` from `dir`: a directory with `dir_flag`, else any other object.
pub fn unlink_at(dir: BorrowedFd, name: &[u8], dir_flag: bool) -> io::Result<()> {
    let name = c_name(name)?;
    let flags = if dir_flag { libc::AT_REMOVEDIR } else { 0 };
    // SAFETY: valid fd and name.
    cvt(unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), flags) })?;
    Ok(())
}

/// `renameat2` flags, by their Linux values (the wire's numbering).
pub mod rename_flags {
    pub const NOREPLACE: u32 = 1;
    pub const EXCHANGE: u32 = 2;
}

/// Sets access and modification times without following a symlink; None leaves a time as it is.
pub fn set_times_at(
    dir: BorrowedFd,
    name: &[u8],
    atime: Option<i64>,
    mtime: Option<i64>,
) -> io::Result<()> {
    let name = c_name(name)?;
    let ts = [timespec(atime), timespec(mtime)];
    // SAFETY: valid fd, name and two timespecs.
    cvt(unsafe {
        libc::utimensat(
            dir.as_raw_fd(),
            name.as_ptr(),
            ts.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    })?;
    Ok(())
}

/// Sets the times of an open file.
pub fn set_times(file: &File, atime: Option<i64>, mtime: Option<i64>) -> io::Result<()> {
    let ts = [timespec(atime), timespec(mtime)];
    // SAFETY: valid fd and two timespecs.
    cvt(unsafe { libc::futimens(file.as_raw_fd(), ts.as_ptr()) })?;
    Ok(())
}

fn timespec(t: Option<i64>) -> libc::timespec {
    match t {
        Some(t) => libc::timespec {
            tv_sec: t.div_euclid(1_000_000_000) as _,
            tv_nsec: t.rem_euclid(1_000_000_000) as _,
        },
        None => libc::timespec {
            tv_sec: 0,
            tv_nsec: libc::UTIME_OMIT as _,
        },
    }
}

/// Sets the permission bits of an open file.
pub fn set_mode(file: &File, mode: u32) -> io::Result<()> {
    // SAFETY: valid fd.
    cvt(unsafe { libc::fchmod(file.as_raw_fd(), (mode & 0o7777) as libc::mode_t) })?;
    Ok(())
}

/// Lists `dir` through readdir and one stat per entry: the portable path, and the reference the
/// bulk listings are tested against.
pub fn list_portable(dir: BorrowedFd) -> io::Result<Vec<RawEntry>> {
    let parent = fstat(dir)?;
    // SAFETY: dup gives a descriptor fdopendir takes over; closedir closes it.
    let dup = cvt(unsafe { libc::dup(dir.as_raw_fd()) })?;
    // SAFETY: `dup` is a valid directory descriptor.
    let d = unsafe { libc::fdopendir(dup) };
    if d.is_null() {
        let err = io::Error::last_os_error();
        // SAFETY: fdopendir failed, so `dup` is still ours.
        unsafe { libc::close(dup) };
        return Err(err);
    }
    // SAFETY: rewind the shared offset so the listing starts at the first entry.
    unsafe { libc::rewinddir(d) };
    let mut out = Vec::new();
    let result = loop {
        // SAFETY: `d` is an open DIR; readdir's entry lives until the next call.
        let ent = unsafe { libc::readdir(d) };
        if ent.is_null() {
            break Ok(());
        }
        // SAFETY: d_name is NUL-terminated.
        let name = unsafe { CStr::from_ptr((*ent).d_name.as_ptr()) }
            .to_bytes()
            .to_vec();
        if name == b"." || name == b".." {
            continue;
        }
        match stat_at(dir, &name) {
            Ok(stat) => {
                let mount_point = stat.mount != parent.mount;
                out.push(RawEntry {
                    name,
                    stat,
                    mount_point,
                });
            }
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {}
            Err(e) => break Err(e),
        }
    };
    // SAFETY: `d` is open and closed once.
    unsafe { libc::closedir(d) };
    result.map(|()| {
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    })
}

/// Reads random bytes from the system.
pub fn random_bytes(buf: &mut [u8]) -> io::Result<()> {
    use std::io::Read;
    File::open("/dev/urandom")?.read_exact(buf)
}

/// The Linux errno for an error of this platform, for the wire (acola-proto: errno is Linux's).
pub fn linux_errno(err: &io::Error) -> u32 {
    err.raw_os_error().map_or(5, to_linux_errno)
}
