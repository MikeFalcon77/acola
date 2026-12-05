# Naïve proof of concept (sshfs)

This is not acola: it is a naïve proof-of-concept implementation of acola's
idea in POSIX sh, with sftp-server and sshfs. It runs a build on a remote Linux
host against the source tree on this machine, without copying the tree there,
and outputs land back in the local tree. It showed the idea works and stays as
the reference; acola itself is `../native`.

```sh
cd my-project
acola buildhost -- make          # or: cargo build, mvn package, ./build.sh …
```

`acola` here and below is this directory's script, not the native client.

## How it works

```
local                                        build host
sftp-server -d $PWD <── ssh stdin/stdout ──> acola-agent
                                              unshare: user + mount + PID namespace
                                               ├─ sshfs -o passive → ~/.acola/work/<id>/src
                                               ├─ bind mounts from .acola-output-dirs
                                               └─ CMD (stdout → stderr; stdout carries SFTP)
```

- One ssh connection. The local `sftp-server` serves the tree; the agent mounts
  it with `sshfs -o passive`, like `rsync --server` speaking over the pipe.
- The mount exists only in the build's mount namespace: other processes on the
  host see an empty `~/.acola/work/<id>/src`.
- The mount path is the same on every run of the same local directory, so
  incremental builds and absolute paths in caches keep working.
- Ctrl-C or a dropped connection kills the whole remote build (PID namespace).
- The build's exit code becomes `acola`'s exit code.

## Setup

Local (macOS or Linux): OpenSSH `sftp-server` (macOS: `/usr/libexec/sftp-server`;
set `ACOLA_SFTP_SERVER` elsewhere, e.g. `/usr/lib/openssh/sftp-server`).

Build host (Linux):

- `sshfs` 3.x and `fusermount3`; `/dev/fuse` usable by your user.
- Unprivileged user namespaces, kernel 4.18+ (FUSE in a user namespace).
  Ubuntu 23.10+ blocks them through AppArmor
  (`kernel.apparmor_restrict_unprivileged_userns=1`): add a profile or relax it.
- util-linux `unshare`, `mountpoint`; an `env` with `--default-signal` (GNU coreutils 8.31+ or
  uutils).

```sh
acola --install buildhost        # copies acola-agent to ~/.acola/bin/
```

On the build host `~/.acola/env` is normally the toolchain directory
([hosts/README.md](../hosts/README.md)): its `bin` goes first in `PATH`, and its `profile`, if
readable, is sourced before the build. It may instead be a file, sourced before the build:

```sh
PATH=$HOME/.acola/toolchains/jdk/bin:$HOME/.acola/toolchains/maven/bin:$PATH
export PATH
```

## Per-project config

`output_dirs` in `.acola` (TOML) in the project root lists directories kept on
the build host:

```toml
output_dirs = ["node_modules", ".next/cache"]
```

The prototype does not parse TOML itself: before each run `acola` runs
`acola-output-dirs`, which turns the top-level `output_dirs` array (it may span
several lines) into the plain list `.acola-output-dirs` in the tree root, one
path per line. The agent
bind-mounts each from the build host's disk (`~/.acola/work/<id>/output/<dir>`),
so heavy intermediate output never crosses the wire. An empty directory is
created locally as the mount point. `.acola-output-dirs` is generated: add it
to your `.gitignore`. Only quoted plain string entries naming in-tree paths are
supported (no globs); inline tables are skipped with a warning.

| Ecosystem | Output dirs | Final output back to the tree |
|---|---|---|
| npm/TS | `node_modules`, `.next/cache`, `.turbo` | `dist/` |
| Rust | `target` | `cp target/release/x dist/` |
| C/C++ | `obj`, or out-of-tree `cmake -B /tmp/…` | `bin/`, `cmake --install` |
| Maven/Gradle | `target` / `build`, `.gradle` | `cp target/*.jar dist/` |
| Go | none (caches live in the host's `~/.cache/go-build`) | `go build -o bin/` |
| .NET | `obj`, `bin` | `dotnet publish -o dist` |

`acola -R HOST CMD` serves the tree read-only.

## Examples and tests

`examples/` holds C, Go, Rust and Java projects; the Rust and Java ones run
their `build.sh` (`acola buildhost ./build.sh`). `tests/smoke.sh HOST` runs
the checks: write-back, exit code, stdout isolation, namespace isolation,
read-only mode, output dirs and incremental builds, Go build, Ctrl-C and
connection-drop cleanup.

## Limits

- Latency: every lookup and read is an SFTP round trip on first access. The
  mount caches attributes and lookups for 10 minutes, which is safe because
  the tree does not change during a build. Fine on a LAN, slow over a WAN.
- SFTP v3 timestamps have one-second resolution, and outputs in output dirs get the
  build host's clock while sources get the local clock: keep clocks in sync.
- The build runs as uid 0 inside the user namespace (mapped to your user);
  npm and a few tools warn about root. The namespace bind-mounts a copy of
  `/etc/passwd` whose uid-0 home is yours, so `~/.m2`, Java's `user.home` etc.
  resolve to your home, not `/root`.
- macOS file names are case-insensitive, Linux tools are not.
- Absolute symlinks in the tree point at the build host's filesystem.
- "Not copied" means not written to the host's disk by the prototype: contents pass
  through its page cache, and output dirs and tool caches (`~/.m2`,
  `~/.cargo`, Go's build cache) keep derived files there.
- sshfs's own stdin/stdout are the only SFTP channel; `scp`/`rsync` from the
  build to your machine are not available.
