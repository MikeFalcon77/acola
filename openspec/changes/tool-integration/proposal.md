# Proposal: tool integration

## Why

rbuild runs any command, but a build is easy to move only if nothing in the project has to change
for it, and if switching between a local and a remote build is one setting, as `CC=distcc` is for
distcc. Popular tools also differ in where their outputs and caches go: Cargo's `target/` holds
gigabytes that should stay on the host, a Maven jar or a CMake executable has to come back. Large
source trees (the Linux kernel, FreeBSD's userland and kernel) add more: names that differ only in
case, out-of-tree output directories, and tens of thousands of files read per build.

## What Changes

- Builds with no change to the project for Rust/Cargo, Go, C/C++ with Make and CMake, Maven and
  npm (also yarn, pnpm, Bun and Gradle), .NET and Python; then Meson, Zig, SwiftPM, sbt and Mix:
  `rbuild HOST -- CMD`.
- A switch like `CC=distcc`: shims for `cargo`, `go`, `make`, `cmake`, `ninja`, `mvn`, `gradle`,
  `npm`, `bun`, `dotnet`, `uv` and friends on PATH; with `RBUILD_HOST` set they build remotely, without it they run the
  local tool.
- Presets per tool, detected from the tree: what stays on the host as scratch, which artifacts come
  back, which caches live in the host user's home.
- A persistent scratch directory per tree on the host (`$RBUILD_SCRATCH`), for in-tree scratch
  paths and for out-of-tree outputs such as a kernel's `O=` directory or FreeBSD's
  `MAKEOBJDIRPREFIX`, with rules that fetch chosen artifacts back.
- Local paths in outputs that name files (`compile_commands.json`), and on Linux hosts an option to
  mount the tree at the same path as on the local machine.
- Large trees: the Linux kernel, FreeBSD's buildworld and buildkernel (on a FreeBSD host, or
  cross-built from a Linux host with FreeBSD's `tools/build/make.py`).
- `rbuild init` writes a commented `.rbuild.toml` from what it detects; `rbuild --explain` shows
  what applies to a build.
- Example projects for each tool, which are also the integration tests.

## Capabilities

### New Capabilities

- `build-tool-integration`: unmodified builds of popular tools, the shim switch, presets, the
  persistent scratch directory, artifact fetching, paths in outputs, and large source trees.

### Modified Capabilities

None: the capabilities this builds on are not archived yet.

## Impact

- Code: presets, shims, `rbuild init` and `--explain` in the client; the scratch root, fetch rules
  and the same-path mount in the agent.
- Users: nothing to change in projects; an optional `.rbuild.toml`.
- Hosts: the tools themselves come from the host or from a build environment (change
  build-environments).
- Order: after native-protocol's M1, large trees after M4
  (`openspec/reference/project/execution-plan.md`, step S15).
