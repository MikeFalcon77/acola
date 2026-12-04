# Proposal: build environments

## Why

A remote build needs the right tools on the host: compilers, SDKs, headers of OS packages, and for
cross builds a toolchain and sysroot per target. Today the user installs them by hand, often as
root, once per host. rbuild should set them up from a short declaration in the project, without
root, the same way on every host it can, and with examples that make cross builds easy.

## What Changes

- A build environment declared in `.rbuild.toml` (`[env]`): a base (the host as it is, or an OCI
  image on Linux), OS packages, toolchains and cross targets.
- Installed on first use, without root, as the user who runs the agent (or the server's account),
  into a content-addressed store under that user's home; reused by every tree and pinned in a lock
  file.
- OS packages in a unified environment: on Linux, an image's own package manager (apt, dnf, apk)
  runs inside a user namespace; on other hosts, a portable unprivileged provider or what the
  administrator installed, checked but never installed by rbuild.
- Toolchains as the agent's user: rustup and its targets, Go, Zig, Node, JDK, Maven, CMake, and
  cross GCC toolchains, checked against upstream checksums.
- Cross-compilation for the supported tools: Rust, Go, C/C++ (Make, CMake), the Linux kernel and
  FreeBSD, with generated CMake toolchain files and linker settings.
- `rbuild env` commands and worked cross-build examples.

## Capabilities

### New Capabilities

- `build-environments`: declared environments, OS packages, toolchains, cross targets, the store,
  sharing on servers, and examples.

### Modified Capabilities

None: the capabilities this builds on are not archived yet.

## Impact

- Code: environment resolution and installers in the agent, the image provider (registry client,
  layer unpacking, user-namespace runtime), `rbuild env` in the client.
- Host: `~/.rbuild/env/` (or the server's directory) grows with environments; nothing outside it
  changes, and no root is used.
- Network: the host downloads images, packages and toolchains from their upstreams.
- Order: after native-protocol's M1 (`openspec/reference/project/execution-plan.md`, step S16);
  server sharing after multi-tenant-server.
