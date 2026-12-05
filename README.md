# acola

Run a build on a faster remote machine against the source tree on your own machine, without
copying the tree there. The build sees your tree through a file system served over the
connection; its outputs come back into your tree before `acola` exits with the build's exit code.

```sh
cd my-project
acola buildhost -- make        # or cargo build, mvn package, npm run build, ./build.sh …
```

## How it compares

Distributed compilers (distcc, icecream, sccache-dist) send compilation units one at a time, a
model that fits C and C++ but not Go, Java, C#, Rust and others, whose compilers work on whole
packages, modules or crates; remote-execution systems (Bazel, Buildbarn, BuildBuddy) need the
build declared in their terms; sync tools (mutagen, rsync) copy the tree to the host. acola runs
the whole, unchanged build on the host's toolchain against the live local tree. The full
comparison is in [openspec/reference/project/requirements.md](openspec/reference/project/requirements.md).

`sshfs/` is a naïve proof of concept, not acola: POSIX sh with `sftp-server` and `sshfs`, written
to show that an unchanged build can run against a tree served over ssh, and not meant for real
use. Its examples (C, Go, Rust, Java) build on a Linux host. See [sshfs/README.md](sshfs/README.md).

## Status

acola is written in Rust with its own protocol. Milestone M1, native acola over ssh with files
fetched on demand, is done: the wire format, the link, the local tree server, the remote file
system and the command with its output are built, the smoke suite passes, and over a WAN link
acola is faster than the prototype on every corpus row compared (task 5.9). Next is M2: the
metadata cache and kept outputs, for warm and incremental builds. How to build, install and use
it is in [docs/usage.md](docs/usage.md). The first release, a prerelease, is
[v2026.12.0-rc0](https://github.com/soylent-io/acola/releases/tag/v2026.12.0-rc0): Linux x86-64
(.deb, .rpm, .tar.gz) and macOS (.zip, with the Linux agent). The benchmarks and the
correctness run below were measured on earlier commits, all contained in it.

- **Design** ([DESIGN.md](DESIGN.md)): how acola works as built: the agent's FUSE file system,
  the native protocol, and how results are copied back.
- **Specs and plan** ([openspec/](openspec/)): the design decisions, specs and tasks of each
  change, and the order of work across them in the
  [execution plan](openspec/reference/project/execution-plan.md).
- **Benchmarks** ([BENCHMARKS.md](BENCHMARKS.md)): clean builds of a corpus of projects on the
  builder, locally, through the prototype and through native acola, from a LAN and a WAN client.
  Over the LAN, builds that keep their outputs on the host take 0–12% longer than local and are
  faster than the prototype on every row; over the WAN, native acola is 1.4 to 14.5 times faster
  than the prototype on the 8 rows run through both.
- **File-system correctness** ([tests/fsx/FSX.md](tests/fsx/FSX.md)): pjdfstest, fsx,
  fsstress and a write-back scenario through native acola, with the issues found ranked by their
  effect on builds: two open (no fallocate, no FIFOs or sockets in the tree) and those fixed
  since.

## Using acola

acola works out of the box: run any build through it as you would locally, and everything the
build writes into the tree comes back before `acola` exits. What comes back crosses the link,
though, so for builds with bulky intermediate output we recommend:

1. Keep intermediate files (objects, caches, dependencies) in their own directories and list them
   in `.acola` in the tree root. They stay on the build host's disk, kept for the next build,
   and are never sent back:

   ```toml
   # .acola
   output_dirs = ["target", "node_modules", "build"]
   ```

2. Have the build copy its final artifacts into a separate directory, such as `dist/`, outside
   those directories. Only that comes back:

   ```sh
   acola buildhost -- sh -c 'cargo build --release && mkdir -p dist && cp target/release/app dist/'
   ```

More in [docs/usage.md](docs/usage.md#output-directories).

## Features

Each group is an OpenSpec change; its `proposal.md` says why, `design.md` how, and `tasks.md` how
far it is. The milestones are in the
[execution plan](openspec/reference/project/execution-plan.md#milestones). ✅ marks what is
done, ⏳ what is in progress, 🗓️ what is planned; in a group that is in progress, each feature has
its own mark.

⏳ **Native protocol** ([native-protocol](openspec/changes/native-protocol/proposal.md), M1–M6)

A FUSE file system on the agent that implements acola's native protocol: the build host's view
of your tree, served on demand from your machine over one connection.

- ✅ **Fast start**: the build starts right after the handshake; nothing is copied first.
- ⏳ **Commands as they are**: the command, stdout and stderr as separate streams, and Ctrl-C over
  every transport (ssh now); output is complete before the exit code.
- ✅ **Results**: outputs are written on the host at disk speed, sent back in the background, and
  applied whole before `acola` exits.
- ⏳ **Incremental builds**: a tree keeps its mount path and persistent output directories (done),
  an encrypted metadata cache and its kept outputs (M2) on the host between sessions, identified
  by a local id, not its path.
- ⏳ **Transports**: ssh first, with your own ssh configuration and the cheapest cipher for your
  machine; direct TLS sockets without ssh (keys added once on both sides); an explicit trusted mode
  and a LAN profile (M5). Any way in: a custom ssh command and a connect command such as
  `virtctl ssh` or `kubectl exec` (done), and direct sessions through forwarded ports (M5).
- ✅ **Observability**: `--stats` per build.

🗓️ **Build environments** ([build-environments](openspec/changes/build-environments/proposal.md))

- A project declares its base image, OS packages, toolchains and cross targets in `.acola`;
  acola installs them on the host without root, as the agent's user, and reuses them.
- Cross builds for Rust, Go, C/C++, the kernel and FreeBSD, with examples.

⏳ **Tool integration** ([tool-integration](openspec/changes/tool-integration/proposal.md))

- ⏳ **Builds as they are**: Cargo, Go, Make, CMake, Maven, Gradle, npm, Bun, .NET (C#, F#) and
  Python projects build without changes (the corpus in [BENCHMARKS.md](BENCHMARKS.md)); Meson, Zig,
  SwiftPM, sbt and Mix follow.
- 🗓️ **A switch like `CC=distcc`**: with acola's shims on PATH, `ACOLA_HOST=buildhost cargo build`
  builds remotely and plain `cargo build` locally.
- ⏳ **Presets** keep bulky outputs (`target/`, `node_modules/`) on the host and bring artifacts back.
- 🗓️ **Checks and scans**: linters, type checkers and security scanners (golangci-lint, govulncheck,
  clippy, tsc, ESLint, mypy, `dotnet format`, clang-tidy, Trivy, Semgrep) offload the same way,
  with their output, exit codes and reports unchanged; git hooks and CI scripts keep working.
- ⏳ **Large trees**: the Linux kernel, FreeBSD's userland and kernel (on a FreeBSD host, or
  cross-built from Linux), with out-of-tree output directories on the host.

🗓️ **Persistent mode** ([persistent-mode](openspec/changes/persistent-mode/proposal.md))

- A local daemon per user and long-lived remote sessions per tree: the mount, metadata, file
  contents in RAM and tool daemons (Gradle) stay between builds, until an idle limit.
- Changes are pushed on save; a barrier at each build's start makes sure the build sees them.
- Several terminals build in one tree at once; one connection per host carries all sessions.

🗓️ **Server mode** ([server-mode](openspec/changes/server-mode/proposal.md))

- `acola-server` under the user's own account, without root, serving several clients of that
  user (laptop, desktop, CI runners) at once.
- Each client isolated (namespaces, cgroups), with limits, a fair queue and drain for maintenance.
- Prometheus `/metrics`, `/healthz` and `/readyz`; `acola-server check` names missing
  prerequisites.

🗓️ **Cluster mode** ([cluster-mode](openspec/changes/cluster-mode/proposal.md))

- A coordinator keeps the fleet's registry and picks a server per session: constraints, affinity
  to a warm session, load, site. It is never on the data path.
- Servers and clients register by key over TLS 1.3, without a CA; clients use `@fleet` as the host.
- Capacity-based distribution, as DMUCS does for distcc: servers report usable CPUs, speed and
  load; the coordinator answers with the servers that have the most capacity left for the build.
- In persistent mode one client holds sessions on several servers, and the coordinator picks the
  one to use per build.
- Running builds go on when the coordinator is down.

🗓️ **Container hosts** ([container-hosts](openspec/changes/container-hosts/proposal.md))

- Builders on demand: a Docker or Podman container, or a Kubernetes pod, started from an image on
  the first build, reused while warm and removed when idle; work directories kept in volumes.

🗓️ **Windows client** ([windows-client](openspec/changes/windows-client/proposal.md))

- A native client on Windows 10/11 (x86-64 and arm64), trees on NTFS and ReFS, Windows' own
  OpenSSH; Linux build hosts.

## Optimizations

Planned in [native-protocol's design](openspec/changes/native-protocol/design.md); D-numbers are its
decisions. The aim: a build over a WAN link waits on the network as little as possible, and on a
LAN acola costs little more than a local disk.

- **Few round trips** (D1, D10): whole directory listings and small files move in one reply, so
  open plus read of a small file costs at most one round trip, and the remote answers lookups of
  missing names itself.
- **Requests stay in the kernel** (D10, D28): long kernel cache timeouts for entries, attributes
  and negative lookups, invalidated on local change, so a known file's system calls never reach
  acola.
- **Priority classes** (D7): demand traffic always preempts pushes and uploads, in both
  directions; within a class the shortest job goes first, round-robin across files.
- **Pacing** (D8): bulk is paced at the bandwidth-delay product from the measured RTT and rate, so
  it fills the link without queueing ahead of demand.
- **Compression only where it pays** (D6): per frame, zstd on slow links and LZ4 on fast ones,
  only when it shortens delivery.
- **Parallel requests** (D9): a parallel build's requests are in flight together.
- **Predictive push** (D12): changed files first, then previous runs' access traces, references
  in the sources and directory structure, filling bandwidth the build does not use.
- **Metadata cache** (D11): listings and attributes kept on the host per tree, encrypted with a
  key only your machine holds, and validated from the local change journal in the first flight
  (FSEvents, USN journal, or a bulk check).
- **Results in the background** (D13): writes complete on the host's disk, are sent back while
  the build runs, and are applied atomically at the end.
- **Kept outputs** (D25): an incremental build reads last build's outputs from the host, not back
  over the link.
- **Cheapest cipher** (D20): ranked per crypto library and CPU class, from measurements.
- **Link setup** (D4, D16): ssh master reuse, optional extra channels for bulk, direct sockets.
- **LAN profile** (D18): no thread hand-offs on the reply path, larger transfer units, in-memory
  listings, when the round trip is under 2 ms.
- **Scale-out and kernel paths** (M6): more lanes and threads where measurements show a gain;
  overlayfs, `LD_PRELOAD` and QUIC are measured before they are ruled out.
- **Persistent sessions** ([persistent-mode](openspec/changes/persistent-mode/proposal.md)): no per-build ssh
  setup, agent start or cold cache; file contents stay in RAM between builds.

## Platforms

- Your machine: macOS (Apple Silicon and Intel), Linux and Windows 10/11.
- Build hosts: Unix with FUSE. Linux first; FreeBSD and macOS later. No root on the host for
  one-shot and persistent modes.
- Older machines, like a 2020 Intel MacBook, are supported, and acola is never slower on them than
  the prototype.

## Security

- Encrypted and authenticated by default (ssh, or TLS 1.3 against pinned keys).
- Source content is never written to the host's disk: it stays in RAM for the session. Only
  output directories, staged outputs and kept outputs (encrypted with a key only your machine
  holds) are on disk.
- A server keeps its clients apart (namespaces, cgroups and limits per client) and shares no
  tree data between them.

## Layout

| Path | What |
|---|---|
| `crates/` | the Cargo workspace's crates: `acola` (the binary), `acola-proto`, `acola-link`, `acola-local`, `acola-remote`, `acola-tools` |
| `docs/` | [usage](docs/usage.md) (install, use, limits, tests) and the generated [protocol](docs/protocol.md) |
| `tests/smoke/` | the smoke suite: `smoke.sh` and its Cargo workspace |
| `tests/fsx/` | file-system correctness: [FSX.md](tests/fsx/FSX.md), the issues by severity, and the run reports |
| `tests/bench/` | the benchmark corpus and scripts; results in [BENCHMARKS.md](BENCHMARKS.md) |
| `examples/` | example projects per build tool, also integration tests |
| `checks/`, `fuzz/`, `scripts/` | platform checks, the decoder fuzz target, build scripts |
| `sshfs/` | the naïve proof of concept ("the prototype"), its examples and smoke tests |
| `DESIGN.md` | how acola works: the agent's FUSE file system, the native protocol, copying back |
| `BENCHMARKS.md` | measured build times |
| `hosts/` | build host and VM setup, toolchain layout |
| `openspec/changes/` | the changes in progress: native-protocol, build-environments, tool-integration, persistent-mode, server-mode, cluster-mode, container-hosts, windows-client, project-requirements |
| `openspec/reference/project/` | the project requirements, the comparison and the execution plan |
