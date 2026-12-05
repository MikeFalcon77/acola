//! Remote platform layer (design.md D23): mounting the tree where only the build sees it, and
//! ending every process of the build. Linux now; FreeBSD and macOS hosts later (task 11.3).

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

use std::ffi::OsString;
use std::path::PathBuf;

/// What the build runs and where.
#[derive(Debug, Clone)]
pub struct Launch {
    /// The agent's own binary, which mounts inside the namespace.
    pub agent: PathBuf,
    /// The tree's host directory, `~/.acola/work/<tree id>`.
    pub work: PathBuf,
    /// The working directory below the mount.
    pub cwd: PathBuf,
    pub argv: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
}
