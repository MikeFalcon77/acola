# File-system issues by severity for builds

From the correctness run of 2026-12-05 (acola 8f64023); details, repros and counts are in
[fs-correctness-2026-12-05.md](fs-correctness-2026-12-05.md) (§ = its issue number).

Severity is judged by what a build does: regular files, directories, symlinks and hard links.
Device nodes are out of scope. Within each section the more serious issue comes first.

## Critical

| # | Issue | Effect on builds | Minimal repro (build command) | Kind | Where | § |
|---|---|---|---|---|---|---|
| C1 | A rewrite of a multiply-linked file lands on another name of the inode (the last one linked or renamed), not on the name written; if that name is removed later in the build, the new content is lost | Silent wrong output, exit 0. Hard links are common in builds: git's `git-*` links, `ln` in `make install`, pnpm/npm stores, ccache/sccache hard-link mode, cargo's `deps/` to `target/` links | `printf one > a; sleep .3; ln a b; sleep .3; printf two >> a; sleep .3; rm b`: locally `a` is "one" | acola bug; not covered by D13's documented deviation | `acola-local/src/apply.rs` `take_content`: `locate(self.local(object))` picks one name | 1 |

## Medium

| # | Issue | Effect on builds | Minimal repro (build command) | Kind | Where | § |
|---|---|---|---|---|---|---|
| M1 | Build-side st_nlink is the number of names the agent has seen, not the inode's count: pre-existing hard links show different counts through different names; an open file shows 1 after its unlink | Tools that detect hard links by `st_nlink > 1` (tar, `rsync -H`, `cp -a`, du, packagers) store copies or miss links; build-side view disagrees with the client | locally `ln d1/a d2/c` (3 names), then `acola HOST -- stat -c %h d1/a d2/c` prints 2, then 3 | acola bug | `acola-remote/src/fs.rs:191`, `names.len().max(1)` | 3 |
| M2 | Results that can't be applied are listed as `?48bcea` or `unknown object 8000…`, not by path | The user can't tell which output is wrong or missing after exit 70 | variant of C1: `: > a; ln a b; sleep .3; printf one >> a; sleep .3; rm b; sleep .3; printf two >> a`: `a` empty, exit 70 `not applied: ?…` | acola bug (spec: "list the paths") | `acola-local/src/node.rs:236` | 2 |
| M3 | Names over 255 bytes are accepted on the build host; the client can't create them | The build succeeds, then acola exits 70; generated long names (hash-based caches) are rare | `touch $(printf 'a%.0s' $(seq 256))` gives exit 70, `Invalid argument` | acola bug | no NAME_MAX check in `acola-remote` (`fuse.rs` create/mkdir/link/rename/symlink/lookup) | 4 |

## Low

| # | Issue | Effect on builds | Minimal repro (build command) | Kind | Where | § |
|---|---|---|---|---|---|---|
| L1 | No fallocate in any mode (EOPNOTSUPP) | glibc `posix_fallocate` and Go's linker fall back to writing; direct `fallocate(2)` callers fail; large outputs are slower | `fallocate -l 1M f` | gap, undocumented | no `fallocate` in `acola-remote/src/fuse.rs` | 8 |
| L2 | ctime is unchanged by rename, link and unlink | Build tools key on mtime; ctime-based caches on the build side (git's index stat data) can miss a rename | `: > f; stat -c %Z f; sleep 1.1; mv f g; stat -c %Z g` prints the same value | acola bug | `acola-remote/src/fs.rs` link/unlink/rename don't touch `ctime` | 7 |
| L3 | mkfifo and Unix-socket bind in the tree return EPERM | Test suites or tools that put a FIFO or socket in the source tree fail; most use /tmp | `mkfifo p` gives `Operation not permitted` | gap, undocumented | `acola-remote/src/fuse.rs:199–210` | 5 |
| L4 | Set-id bits on the Mac in a directory whose group isn't the user's: a new file's setgid drops silently, an existing file's chmod fails whole (exit 70) | Rare: setuid/setgid outputs, under group-wheel dirs such as /tmp | `printf x > new; chmod 2755 new; chmod 6555 pre` | acola bug, Mac only | `apply.rs` `fchmod` (≈1080) vs `fchmodat` (≈887) | 9 |
| L5 | atime is reported as the mtime; utimensat's atime is dropped | Hardly any build reads atime | `touch f; touch -a -d @1000000000 f; stat -c %X f` | deviation, undocumented | `acola-remote/src/fuse.rs:72` | 6 |

## Documented, by design, or not applicable

| Issue | Status | § |
|---|---|---|
| A rewrite of a hard-linked file that existed before the build splits its links (the name written gets the content, the others keep the old) | documented deviation D13, the known limitation | 11 |
| Paths over the Mac's 1,024-byte PATH_MAX and symlink targets of 1 KiB or more are not applied | by design: exit 70 with the list | 10 |
| Device nodes (block, char) | out of scope; they need CAP_MKNOD and fail in the baseline too | 5 |
| pjdfstest's uid-switching and chown tests (5,289) | N/A: acola's namespace maps uid 0 only | — |
| Directory mtimes on the client are the apply time (explicit `touch` on dirs and symlinks does come back) | expected | — |
| umask 002 on the build host vs 022 on the Mac (0664 vs 0644) | build host environment | — |

## What passed

- fsx: 14 of 14 on both clients (buffered, mmap, O_DIRECT, 8 concurrent, about 5.8M ops), and
  the client's files match the build's byte for byte.
- Write-back scenario: everything without a rewritten hard link. That covers the 21-link
  binary, rename over existing names, a name recreated 10 times, chmod, mtimes before the birth
  time and in the future, symlinks, empty directories, directory renames and type changes.
- pjdfstest: identical per-test results from the Linux and Mac clients.
