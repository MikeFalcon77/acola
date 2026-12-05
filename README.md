# acola

Run a build on a faster remote machine against the source tree on your own machine, without
copying the tree there. The build sees your tree through a file system served over the
connection; its outputs come back into your tree before `acola` exits with the build's exit code.

```sh
cd my-project
acola buildhost -- make        # or cargo build, mvn package, npm run build, ./build.sh …
```

## Status

- `sshfs/`: the working prototype (POSIX sh, `sftp-server` and `sshfs`). Its examples (C, Go,
  Rust, Java) build on a Linux host today. See [sshfs/README.md](sshfs/README.md).
- `native/`: the Rust implementation with its own protocol. It is designed, not built yet: the
  design, specs and tasks are in [openspec/](openspec/), and the order of work is in the
  [execution plan](openspec/reference/project/execution-plan.md).

## Features

Prototype (now):

- One ssh connection; nothing to install on the host but the agent script and `sshfs`.
- The tree is mounted only inside the build's private namespace and disappears afterwards.
- `.acola-scratch` keeps listed directories (`node_modules`, `target`) on the host's disk.
- Ctrl-C or a dropped connection kills the whole remote build.

Native version (designed):

- **Fast start**: the build starts right after the handshake; nothing is copied first.
- **Few round trips**: whole directories and small files per reply; requests the build waits on
  go before predicted data and uploads, in both directions.
- **Prediction**: metadata and files the build will read are pushed ahead, from traces of earlier
  runs and from what changed locally.
- **Builds as they are**: Cargo, Go, Make, CMake, Maven, Gradle, npm, Bun, .NET (C#, F#) and Python
  projects build without changes; Meson, Zig, SwiftPM, sbt and Mix follow. With acola's shims on PATH, `ACOLA_HOST=buildhost cargo build` builds remotely and plain
  `cargo build` locally, as `CC=distcc` switches distcc. Presets keep bulky outputs (`target/`,
  `node_modules/`) on the host and bring artifacts back.
- **Checks and scans**: linters, type checkers and security scanners (golangci-lint, govulncheck,
  clippy, tsc, ESLint, mypy, `dotnet format`, clang-tidy, Trivy, Semgrep) offload the same way, with their output,
  exit codes and reports unchanged; git hooks and CI scripts that call them keep working.
- **Large trees**: the Linux kernel, FreeBSD's userland and kernel (on a FreeBSD host, or
  cross-built from Linux).
- **Build environments**: a project declares its base image, OS packages, toolchains and cross
  targets in `.acola.toml`; acola installs them on the host without root, as the agent's user,
  and reuses them. Cross builds for Rust, Go, C/C++, the kernel and FreeBSD, with examples.
- **Incremental builds**: a tree keeps its mount path, a persistent scratch directory, an
  encrypted metadata cache and its kept outputs on the host between sessions, identified by a
  local id, not its path.
- **Results**: outputs are written on the host at disk speed, sent back in the background, and
  applied whole before `acola` exits; stdout and stderr stay separate.
- **Transports**: ssh first, with your own ssh configuration and the cheapest cipher for your
  machine; direct TLS sockets without ssh (keys added once on both sides); an explicit trusted mode
  and a LAN profile. Any way in: a custom ssh command, a connect command such as
  `virtctl ssh` or `kubectl exec`, and direct sessions through forwarded ports.
- **Builders on demand**: a Docker or Podman container, or a Kubernetes pod, started from an image
  on the first build, reused while warm and removed when idle; work directories kept in volumes.
- **Modes**: one-shot (default); persistent (a local daemon and a long-lived remote session);
  a server for several clients of one user, isolated from each other; a cluster whose coordinator picks a server from a fleet.
- **Observability**: `--stats` per build; Prometheus metrics for the daemon, servers and the
  coordinator.

## Platforms

- Your machine: macOS (Apple Silicon and Intel), Linux and Windows 10/11.
- Build hosts: Unix with FUSE. Linux first; FreeBSD and macOS later. No root on the host for
  one-shot and persistent modes.
- Older machines, like a 2020 Intel MacBook, are supported, and acola is never slower on them than
  the prototype.

## Security

- Encrypted and authenticated by default (ssh, or TLS 1.3 against pinned keys).
- Source content is never written to the host's disk: it stays in RAM for the session. Only
  scratch directories, staged outputs and kept outputs (encrypted with a key only your machine
  holds) are on disk.
- A server keeps its clients apart (namespaces, cgroups and limits per client) and shares no
  tree data between them.

## How it compares

Distributed compilers (distcc, icecream, sccache-dist) send single compile steps; remote-execution
systems (Bazel, Buildbarn, BuildBuddy) need the build declared in their terms; sync tools (mutagen,
rsync) copy the tree to the host. acola runs the whole, unchanged build on the host's toolchain
against the live local tree. The full comparison is in
[openspec/reference/project/requirements.md](openspec/reference/project/requirements.md).

## Benchmarks

Measured build times on the builder: locally, through the prototype and through native acola,
from a LAN and a WAN client: [BENCHMARKS.md](BENCHMARKS.md).

## File-system correctness

pjdfstest, fsx, fsstress and a write-back scenario through native acola, with the issues found
ranked by their effect on builds and the ones fixed since: [native/bench/FSX.md](native/bench/FSX.md).

## Layout

| Path | What |
|---|---|
| `sshfs/` | the prototype, its examples and smoke tests |
| `BENCHMARKS.md` | measured build times |
| `native/bench/FSX.md` | file-system correctness issues by severity, open and fixed |
| `openspec/changes/` | the changes in progress: native-protocol, persistent-mode, server-mode, cluster-mode, windows-client, tool-integration, build-environments, container-hosts, project-requirements |
| `openspec/reference/project/` | the project requirements, the comparison and the execution plan |
