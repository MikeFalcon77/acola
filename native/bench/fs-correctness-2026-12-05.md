# File-system correctness run, 2026-12-05

First run of POSIX and stress suites through native acola at 8f64023 (`feature/remote-fs-c4a4aa`
with the birth-time fix). Nothing was fixed; this lists what was found. The fixes (a70f836) were
re-run the same day on main; see "Re-run on main" below.

## Re-run on main (3bcc827, the fixes of a70f836)

Same suites, parameters and trees as below, with the installed binaries instead of `--agent`:

- **Mac client:** `acola` sha256 b70fa15dfb20e4cd…;
- **agent:** the build host's installed `acola-agent` sha256 3c48bd8c1af1c1fa…;
- **Linux client:** that same agent binary, run as `acola`, from the build host to itself.

All results below used this pair. Earlier partial runs on other builds of main were discarded.

| Suite | Client | Result | Before (8f64023) |
|---|---|---|---|
| fsx, 14 runs | Linux, Mac | 14 of 14; client files match the build's byte for byte | same |
| fsstress seeds 11, 22, 33, then 12 | Linux | rc 0, 0 not applied, no entry differs (3,208–6,571 entries) | 66 / 47 / 24 / 304 entries differ; seed 22 exit 70 |
| fsstress seeds 11, 22, then 12 | Mac | exit 70: 318 / 333 / 321 not applied, all symlink targets of 1 KiB or more and their later renames (L3); 184 / 204 / 190 entries only on the build; nothing else differs | the same, plus 75 nlink-only entries in seed 12 |
| pjdfstest (8,798 tests) | Linux | 2,774 pass. Of the tests that pass in the baseline, 89 fail directly and 646 as cascades, all from mkfifo, mknod of a FIFO or socket and bind (issue 5) | 125 direct, 648 cascades; utimensat/09 bailed out after 1 of 7, now 7 of 7 |
| pjdfstest | Mac | the same, test for test; exit 70 with 29 not applied: 27 paths over 1,024 bytes and 2 top directories of such paths (issue 10) | 50 not applied (adds 6 long names, issue 4, and 15 set-id EPERM, issue 9) |
| write-back scenario, 2 sessions | Linux | no difference from the build | issue 1 |
| write-back scenario | Mac | only modes: umask (Not acola) and `m2755` arriving as 0755 (setgid dropped, the fix for issue 9) | issues 1, 9 |

Issues 1, 2, 3, 4, 6, 7, 9 and 11 are fixed in these runs; 5, 8 and 10 are unchanged.

Probes from the Mac, same pair:

- issue 1's repros: `a` reads `onetwo`; with pre-existing links every name gets the new content
  and nlink stays 3;
- the git Makefile pattern behind the 0-byte `git` of the WAN benchmark (an issue 1 case):
  ```sh
  : > git; sleep 0.3; head -c 13000000 /dev/urandom > git.new; cat git.new > git; sleep 0.3
  i=1; while [ $i -le 144 ]; do rm -f git-b$i && ln git git-b$i; i=$((i+1)); done
  sleep 0.5; printf v >> git
  ```
  and `install -m 755` over a file with 3 links: every name matches the build;
- the ESTALE pattern of the Maven and Gradle benchmarks, three sessions: jars copied, then
  `touch -r` and an append after they were placed; and a lock file rewritten in place 8 times
  0.2 s apart, then removed and recreated
  (`fd=os.open(lock, O_RDWR|O_CREAT); os.pwrite(fd, data, 0); os.close(fd)`): no ESTALE, exit 0;
- atime kept, directory nlink 2 + subdirectories, ENAMETOOLONG for a 256-byte name;
- still open: `mkfifo` gives EPERM, `fallocate` EOPNOTSUPP.

## Setup

- **Build host:** the development host, Ubuntu 26.04.1 VM, kernel 7.0, ext4. The agent is
  built there from 8f64023 (sha256 b4245690…) and used from its own path through `--agent` in every
  run, never the shared `~/.acola/bin/acola-agent`. It runs as the login user, no root.
  The build runs as uid 0 of acola's user namespace, which maps only that uid.
- **Clients:**
  - the Intel Mac client, case-insensitive APFS, about 120 ms from the build host;
  - a Linux client: the same build host reaching itself over ssh (`localhost`), with its tree on
    ext4. No other Linux client was reachable without the benchmark VMs.
- **Suites:** built from source in the build host's home, no packages installed (none of them is
  packaged in Ubuntu 26.04):
  - pjdfstest 85a8aea;
  - fsx and fsstress from xfstests d07dca7 (fsstress against `xfslibs-dev` headers unpacked from
    the .deb, not installed);
  - LTP b603b3a's fsstress, built but not used: it has far fewer operations.
- **Baseline:** pjdfstest also ran in a plain ext4 directory inside
  `unshare --user --map-root-user --mount`, the same uid mapping as acola's namespace. A test that
  fails there too is not applicable here.

## Results per suite

| Suite | Client | Passed | Failed | Skipped / N/A | Notes |
|---|---|---|---|---|---|
| pjdfstest (8,827 tests planned, 8,792 ran) | Linux | 2,730 | 773 that pass in the baseline: 125 direct + 648 cascades from mknod/mkfifo/bind | 5,289 fail in the baseline too (N/A: other uids, device nodes); 30 skipped by pjdfstest (rename/22, `rename_ctime` for an unknown fs); utimensat/09 bails out after 1 of 7 | 148 tests that fail in the baseline pass through acola (mostly rename/09, rename/10 and unlink/11, sticky-directory tests that switch uid) |
| pjdfstest | Mac | same 2,730 | same 773, test for test | same | acola exits 70: 50 results not applied (issues 4, 9, 10) |
| fsx: 3 × 1M ops, 8 MiB file, O_DIRECT, no mmap, 8 concurrent × 300k | Linux | 14 of 14 | 0 | fallocate (all modes), dontcache and atomic writes turned off by fsx (issue 8) | client copies match the build's final files byte for byte |
| fsx, same set | Mac | 14 of 14 | 0 | as above | client copies match byte for byte; 2 min 51 s |
| fsstress (xfstests), 8 procs × 5,000 ops, seeds 11, 22, 33; then seed 12 in a second session over seed 11's tree | Linux | every run ends rc 0, no hang; 3,208–6,571 entries compared per run | entries that differ from the build's view (wrong content in brackets): seed 11: 66 (35), seed 22: 47 (26), seed 33: 24 (12), seed 12: 304 (18). Every one is a file that is or was multiply linked (issue 1) or a build-side nlink (issue 3) | ops the fs lacks fail as fsstress expects (issues 5, 8) | seed 22 exits 70 with "unknown object" (issue 2) |
| fsstress, 8 procs × 1,500 ops (sized for the WAN link), seeds 11, 22; then seed 12 over seed 11's tree | Mac | every run ends rc 0; 760–1,633 entries compared | no wrong content. Seed 12 has 75 entries that differ only in build-side nlink (issue 3) | every run exits 70: 318/333/321 not applied, all symlinks with targets of 1 KiB or more, which macOS refuses (issue 10), and their later renames; 184/204/190 such symlinks are missing locally, nothing else | |
| write-back scenario (2 sessions) | Mac | all but the items below | 2 (issues 1, 9); issue 11 as documented | | |
| write-back scenario | Linux | all but the items below | 1 (issue 1); issue 11 as documented | | |

## Issues

Severity is a guess at the effect on real builds.

### 1. A rewrite of a multiply-linked file lands on the wrong name; the content can be lost silently (acola bug, high)

- **Test:** write-back scenario (run 2: `n1`, `hl2`), fsstress (every seed), and a probe.
- **Expected:** the documented deviation (design.md D13: "A rewritten file is a new object: its
  other hard links keep the old content") says the name the build wrote gets the new content.
- **Actual:** the new content goes to another name of the inode, apparently the last one the
  journal linked or renamed. The name the build wrote keeps the old content. If the build then
  removes that other name, the new content is gone and acola exits 0.
- **Repro** (any client):
  ```sh
  acola HOST -- sh -c 'printf one > a; sleep 0.3; ln a b; sleep 0.3; printf two >> a; sleep 0.3; rm b'
  cat a    # "one"; the build saw "onetwo"
  ```
  The same holds for files that existed locally before the build: with `d1/a`, `d1/b` and
  `d2/c` linked, `printf x >> d1/a; ln d1/a d1/new; rm d1/b` leaves `d1/a` and `d2/c` with the old
  content and `d1/new` alone with the new one.
  Variant with an error: `: > a; ln a b; sleep 0.3; printf one >> a; sleep 0.3; rm b; sleep 0.3; printf two >> a`
  leaves `a` empty, and acola exits 70 with `not applied: ?48bcea: No such file or directory`.
- **Classification:** acola bug. Which name gets the content, and the loss, aren't covered by the
  documented deviation. It violates result-writeback's "Outputs appear whole … with its final
  content".
- **Cause (guess):** CLOSE_WRITE names the object, not a path. For a file already on disk,
  `acola-local/src/apply.rs` `take_content` (about line 918) resolves the object with
  `self.locate(self.local(object))`, which yields one name of the inode. `place` then renames the
  new content over that name only. Fixing the deviation itself (link the new content to every name)
  would fix both.

### 2. Results that can't be applied are not named by path (acola bug, medium)

- **Test:** fsstress seed 22 (`acola: not applied: unknown object 80000000000006e6`, twice per
  object) and issue 1's variant (`not applied: ?48bcea: …`).
- **Expected:** result-writeback: "acola SHALL exit 70 and list the paths".
- **Actual:** an object id, or `?` and a hex id, so the user can't tell which output is wrong.
- **Repro:** issue 1's variant. Or, from a Linux client, `fsstress -d st -s 22 -n 5000 -p 8 -l 1`
  (xfstests) as the build, twice for the same object, nondeterministically.
- **Classification:** acola bug. The underlying divergence is issue 1.
- **Cause (guess):** the applier's failure path formats an unresolved NodeRef when the object has
  no known name: `acola-local/src/node.rs:236` prints `?{node:x}` when the node has no path.

### 3. st_nlink on the build host counts only the names the agent has seen (acola bug, medium)

- **Test:** write-back scenario run 2 (the 21-link binary shows nlink 11 through names in `bin/`
  and 21 through names in `bin/more2/`), fsstress pass 2 (193 files and 88 symlinks differ only in nlink), pjdfstest
  unlink/14.t:4 and rename/24.t:4,5,8,9.
- **Expected:** the inode's link count: the local nlink adjusted by the session's links and
  unlinks; 0 after the last name of an open file goes; for directories, 2 + subdirectories (or a
  consistent 1).
- **Actual:**
  - a pre-existing file linked 3 times locally shows nlink 2 through a directory that holds 2 of
    its names, until the third name is looked up;
  - an open file after its unlink shows nlink 1;
  - directories always show 1.
- **Repro:** locally `mkdir d1 d2; echo x > d1/a; ln d1/a d1/b; ln d1/a d2/c`, then
  `acola HOST -- stat -c %h d1/a d2/c` prints 2, then 3.
  For an open file: pjdfstest `open N O_RDONLY : unlink N : fstat 0 nlink` gives 1.
- **Classification:** acola bug. Tools that find hard links by `st_nlink > 1` (tar, `rsync -H`,
  `cp -a`, du) may store the links as copies when the count reads 1.
- **Cause:** `acola-remote/src/fs.rs:191`, `nlink: self.names.len().max(1)`. It ignores the
  nlink the client sends in DIR entries, and the `max(1)` keeps 1 for an unlinked file.

### 4. Names longer than NAME_MAX are accepted (acola bug, medium)

- **Test:** pjdfstest mkdir/02, open/02, link/02, rename/01, symlink/02 (create with a 256-byte
  name: expected ENAMETOOLONG, got 0); chmod/02, chown/02, truncate/02, ftruncate/02, unlink/02,
  rmdir/02 (expected ENAMETOOLONG, got ENOENT). 13 tests.
- **Expected:** ENAMETOOLONG for a component over 255 bytes, as statfs's `namelen` 255 says.
- **Actual:** the build creates the name. The client can't apply it: EINVAL on Linux,
  ENAMETOOLONG on the Mac, and acola exits 70.
- **Repro:** `acola HOST -- touch $(printf 'a%.0s' $(seq 256))`: the build succeeds, then
  `not applied: …: Invalid argument (os error 22)`, exit 70.
- **Classification:** acola bug.
- **Cause:** no length check on names in `acola-remote` (`fuse.rs` create/mkdir/mknod/symlink/link/
  rename/lookup). The kernel leaves that to the FUSE server.

### 5. FIFOs, sockets and device nodes can't be created (acola gap, not documented; medium-low)

- **Test:** pjdfstest mkfifo/*, mknod/*, and every test that creates a fifo or socket
  (chmod/00, chown/00, link/00, rename/00, rename/13, rename/23, unlink/00, open/…): 102 mkfifo
  and 93 bind EPERM, then 648 cascades.
- **Expected:** mkfifo(2) and bind(2) to a path succeed as the user (device nodes need
  CAP_MKNOD and fail in the baseline too).
- **Actual:** EPERM for every mknod, including S_IFIFO and S_IFSOCK.
- **Repro:** `acola HOST -- mkfifo p` gives `mkfifo: cannot create fifo 'p': Operation not permitted`.
- **Classification:** acola gap. Neither design.md nor the specs mention special files. Builds or
  test suites that make a FIFO or a Unix socket in the tree fail.
- **Cause:** `acola-remote/src/fuse.rs:199–210`, `mknod` answers EPERM. A FIFO or socket could
  live on the build host only, like a scratch file, since neither has content to send back.

### 6. atime is not kept (acola deviation, not documented; low)

- **Test:** pjdfstest utimensat/00:4,9, 02:4,7, 04:4,7, 05:5,7,10, 08:5 (atime expected
  1900000000, got the mtime 1950000000 or now). utimensat/09 bails out ("could not determine if
  file system has 32-bit or 64-bit st_* fields") because its atime probe reads the mtime.
- **Expected:** utimensat sets atime; stat returns it.
- **Actual:** stat's atime is always the mtime.
- **Repro:** `acola HOST -- sh -c 'touch f; touch -a -d @1000000000 f; stat -c %X f'` doesn't
  print 1000000000.
- **Classification:** deviation; neither design.md nor the specs mention atime. Few builds read
  atime.
- **Cause:** `acola-remote/src/fuse.rs:72`, `atime: time(a.mtime)`. SETATTR's atime is not stored.

### 7. ctime doesn't change on rename, link or unlink (acola bug, low)

- **Test:** pjdfstest link/00.t:134 (link doesn't update the file's ctime) and rename/23.t:7
  (rename over a multiply-linked target doesn't update the remaining link's ctime). rename/22
  (rename updates ctime) is skipped by pjdfstest for an unknown file system, but fails by hand.
- **Expected:** link(2) and unlink(2) update the inode's ctime (POSIX); Linux file systems also
  update it on rename.
- **Actual:** unchanged. chmod and write do update it.
- **Repro:**
  ```sh
  acola HOST -- sh -c ': > f; stat -c %Z f; sleep 1.1; mv f g; stat -c %Z g; sleep 1.1; ln g h; stat -c %Z g'
  ```
  It prints the same value three times.
- **Classification:** acola bug, low: build tools use mtime, but ctime is the inode's version in
  acola's own design (D3) on the client side.
- **Cause (guess):** `acola-remote/src/fs.rs` link/unlink/rename don't touch the node's `ctime`.

### 8. fallocate isn't supported (acola gap, not documented; low)

- **Test:** fsx at start: every fallocate mode disabled (mode 0, KEEP_SIZE, PUNCH_HOLE,
  ZERO_RANGE, COLLAPSE_RANGE, INSERT_RANGE, UNSHARE_RANGE, WRITE_ZEROES); xfstests fsstress
  fallocate/punch/zero/collapse/insert ops fail with EOPNOTSUPP. ext4 in the baseline supports
  all but UNSHARE_RANGE and WRITE_ZEROES.
- **Expected:** at least mode 0 and PUNCH_HOLE.
- **Actual:** EOPNOTSUPP. glibc's `posix_fallocate` falls back to writing zeros, so most callers
  still work, slower. Direct `fallocate(2)` callers fail.
- **Repro:** `acola HOST -- fallocate -l 1M f` prints "fallocate failed: Operation not supported".
- **Classification:** gap.
- **Cause:** no `fallocate` in `acola-remote/src/fuse.rs` (fuser answers ENOSYS, which the
  kernel turns into EOPNOTSUPP).

### 9. Set-id bits handled two ways when the client can't set them (acola bug, low, Mac)

- **Test:** write-back scenario on the Mac (`m2755`); pjdfstest chown/00 on the Mac: 15 results
  not applied with EPERM. Only in a directory whose group is not one of the user's groups (the
  test tree was under `/private/tmp`, group wheel); with group staff all apply.
- **Expected:** one behaviour, either drop the bit and report it, or fail.
- **Actual:**
  - a new file's mode 2755 arrives as 0755 silently, exit 0;
  - `chmod 6555` on an existing file fails as a whole (it keeps 0644, not even 0555), exit 70
    `not applied: pre: Operation not permitted`.
- **Repro:** in a tree in a wheel-group directory, with `pre` existing:
  `acola HOST -- sh -c 'printf x > new; chmod 2755 new; chmod 6555 pre'`.
- **Classification:** acola bug, low.
- **Cause:** the new-file path uses `fchmod` on the temporary file (`apply.rs` about line 1080),
  which macOS lets drop S_ISGID. `set_attr` uses `fchmodat` (`apply.rs` about line 887), which
  returns EPERM.

### 10. Paths longer than the client's PATH_MAX are not applied (documented mechanism; N/A)

- **Test:** pjdfstest */03.t on the Mac: 26 deep paths of about 1,027 bytes. fsstress on the Mac:
  symlinks with targets of 1 KiB or more (Linux allows 4 KiB).
- **Actual:** the build creates them (Linux PATH_MAX 4096); the Mac client reports
  `File name too long (os error 63)` and acola exits 70.
- **Classification:** documented: results that can't be applied exit 70 with the list, like case
  collisions. Not applicable to builds.

### 11. Rewriting a hard-linked file that existed before the build splits its links (documented)

- **Test:** write-back scenario run 1, `pre/hl/orig` with `l1`, `l2`.
- **Actual:** `orig` gets the new content and becomes its own file; `l1` and `l2` keep the old
  content (nlink 3 becomes 1 + 2). The name written got the content here because the journal
  had no later link (compare issue 1).
- **Classification:** documented deviation (D13) and the known limitation.

## Not acola

- **umask:** the build host's login umask is 002, the Mac's 022, so files and directories come
  back 0664/0775 where a local run makes 0644/0755. acola carries the build's modes exactly; the
  umask is the build host's environment. Fixed since (f7897d3): the build runs under the
  client's umask.
- **Directory mtimes** on the client are the time the applier last changed the directory. Times the build set explicitly on directories and symlinks (`touch -h`) arrive unchanged.
- **`touch -t`** reads local time, so explicit mtimes differed by the time-zone gap until the
  scenario set `TZ=UTC`.
- **GNU `mv a b`** with `a` and `b` hard links of one inode fails ("are the same file") where
  BSD `mv` succeeds; the scenario uses `rename(2)` from perl.
- **pjdfstest's uid tests** (`-u 65534`, chown to 65534) can't run in acola's namespace, which
  maps uid 0 only; they fail in the baseline too.

## What passed

- fsx: data integrity in every mode tried (buffered, mmap read and write, O_DIRECT, copy_range,
  8 concurrent processes); the client's results match the build's byte for byte.
- Write-back scenario:
  - a 1.2 MB binary with 20 hard links in two directories: content, mode 0755, one inode with
    21 names, mtime;
  - rename over existing names (new and pre-existing targets);
  - a name deleted and recreated 10 times (new and pre-existing);
  - chmod 600, 750, 444 and a 0700 directory;
  - mtimes before the birth time (1975, 2000) and in the future, on new and pre-existing files
    and on a hard-linked pair;
  - symlinks (relative, absolute, dangling, to a directory, replaced), empty and nested empty
    directories;
  - renames of directories with contents (new, pre-existing, nested);
  - removed files and directories;
  - in session 2, an unchanged 1.2 MB rewrite of the 21-link file, which keeps its inode and
    links ("1 unchanged");
  - attribute changes on a pre-existing hard-linked pair (both names);
  - type changes (directory to file, file to directory, symlink to file, file to symlink);
  - truncation to 0 and extension with a hole on unlinked files.
- No hang, crash or agent error in any run; every session ended with no process left.

## Files

Scripts and logs stay outside the repository (the scenario scripts `setup.sh`, `build.sh`,
`build2.sh`, `manifest.pl` and `drive.sh` can be added on request).
