# Tasks

Needs native-protocol's M1 (`openspec/reference/project/execution-plan.md`, step S16); task 4.4
also needs server-mode. Gates run now on a Linux build host from an older Intel Mac client
(`openspec/config.yaml` maps these kinds to what is available); group 5
repeats them elsewhere and blocks no step.

## 1. Groundwork

- [ ] 1.1 On each Linux build host at hand, without changing anything: unprivileged user namespaces, subordinate ids for the user, and whether apt, dnf and apk run as root inside a user namespace over an unpacked image; record in design.md E3
- [ ] 1.2 `.acola.toml` `[env]` and `.acola.lock` formats, resolution to an environment id; verify with tests that equal declarations give equal ids and that the lock pins every version

## 2. Store and image provider

- [ ] 2.1 The store (design.md E6): content ids, manifests, read-only files, one install per id under a lock, garbage collection; verify that two concurrent builds install once, and that a killed install leaves nothing a later build uses
- [ ] 2.2 OCI images (E3): registry client, digest checks, unpacking without root, the build runtime in user, mount and PID namespaces, package layers; verify the "Headers from a package" and "Files outside the store" scenarios on a Linux build host

## 3. Toolchains

- [ ] 3.1 Installers (E4) for rustup, Go, Zig, Node, Bun, Temurin, Maven, Gradle, CMake, Ninja, Bootlin GCC, the .NET SDK, Python through uv, Meson, Swift, sbt, Erlang/OTP and Elixir, the Android SDK tools and the checkers and scanners, with checksums; verify the "First and second build" scenario for each, and that a corrupted download is refused

## 4. Cross-compilation and use

- [ ] 4.1 Targets (E5) for Rust, Go with cgo, CMake, Make, .NET (`linux-arm64`, `osx-arm64`, `win-x64`), Python wheels with a Rust extension, Zig and SwiftPM; verify the "Rust for arm64 Linux" and "CMake with a toolchain file" scenarios
- [ ] 4.2 Kernel and FreeBSD targets (E5): `ARCH`/`CROSS_COMPILE` and `LLVM=1`, LLVM for `make.py`; verify the "Kernel for arm64" scenario and tool-integration task 4.3's FreeBSD kernel with this environment
- [ ] 4.3 npm native modules for another target; verify a project with one native module builds for aarch64, or record in design.md E5 why it cannot
- [ ] 4.4 Servers (E7), after server-mode: the server's store, read-only to clients' builds, installs in their own session holder; verify the "Two clients, one toolchain" scenario
- [ ] 4.5 `acola env add`, `show`, `install`, `update` and `gc` (E8), the "cannot provide" messages (E2), and `native/examples/cross/`; verify the "Every example" and "Host that cannot provide a base" scenarios (the latter with a fake host description), and that `native/README.md`'s environment section runs as written
- [ ] 4.6 Gate on a Linux build host: every cross example builds through acola from an older Intel Mac client; a second build of each installs nothing (counter: bytes downloaded by the host); record install times and store sizes in design.md

## 5. Later environments (no step waits for these)

- [ ] 5.1 Linux arm64 build host: images and toolchains for arm64 hosts; verify the gate's examples there
- [ ] 5.2 FreeBSD and macOS build hosts: pkgsrc in an unprivileged prefix, toolchain installers, `targets`; verify the "Declared environment", "No root, nothing system-wide" and "Cross-compilation" requirements that the providers can meet there, and record E2's [?] facts
