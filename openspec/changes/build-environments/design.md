# Design: build environments

Marks: **[v]** checked, with how and when; **[?]** still to check, with the task that checks it.
Numbers marked "est." are estimates to be replaced by measurements.

## Context

Builds run with the host's tools (native-protocol). Hosts are Unix with FUSE, Linux first
(native-protocol D23), and acola needs no root there (project-requirements P4). Tool presets
(tool-integration T3) know what each tool needs. This change gives builds the tools they need,
including for other targets, without root.

**Goals:** one declaration per project; no root; the same declaration on every host that can
satisfy it; cross builds for the supported tools with examples.

**Non-Goals:**

- Installing anything system-wide, or with sudo.
- A general container runtime: images are a source of root file systems for builds, nothing more.
- Windows targets beyond what the toolchains give (Rust's and Go's own Windows targets, Zig's).

## Decisions

### E1. What an environment is

```toml
[env]
base = "image:docker.io/library/debian:bookworm"   # or "host" (default)
packages = ["build-essential", "libssl-dev", "pkg-config"]
toolchains = ["rust@1.83", "zig@0.13", "cmake@3.31"]
targets = ["aarch64-unknown-linux-gnu", "x86_64-unknown-freebsd"]

[env.vars]
RUSTFLAGS = "-C target-cpu=x86-64-v2"
```

- acola resolves the declaration on the host (image digest, package versions, toolchain
  versions) into an environment id, the hash of the resolved list, and installs it once into the
  store (E6). Later builds with the same declaration reuse it.
- The resolution is written to `.acola.lock` in the tree (it comes back as a result), so the next
  build and other hosts install the same versions. `acola env update` resolves again.
- The build runs with the environment's PATH and variables, and with an image base, inside the
  image's root file system with the tree mounted.
- Environments are per host and tree setting: `[hosts.<name>.env]` overrides `[env]` for one host.

### E2. Providers per host

| | Linux | FreeBSD | macOS |
|---|---|---|---|
| `base = "host"` | yes | yes | yes |
| `base = "image:..."` | OCI image as a root file system in a user namespace (E3) | no [?] (jails need root) | no |
| `packages` | the image's package manager in the user namespace; with `base = "host"`, pkgsrc in an unprivileged prefix | pkgsrc in an unprivileged prefix [?] task 5.2, or checked against `pkg` | pkgsrc in an unprivileged prefix [?] task 5.2, or checked against Homebrew |
| `toolchains` | installers (E4) | installers where upstream ships FreeBSD builds | installers |
| `targets` | E5 | E5 | E5 |

- The same `[env]` works on every host whose providers can satisfy it. Before the build starts,
  acola names each item a host cannot provide and the host setting that would ("packages need
  `base = image:...`, which this FreeBSD host cannot run; use pkgsrc or ask the administrator to
  install: ...").
- pkgsrc is the portable choice for OS packages without root: it bootstraps unprivileged into a
  prefix on Linux, the BSDs and macOS. It builds from source, so a first install is slow; its
  results are shared through the store (E6).

### E3. OCI images without root (Linux)

- The agent pulls an image from its registry by tag or digest (registry HTTP API, layers verified
  by digest), unpacks the layers into the store with every file owned by the agent's user, and
  keeps them read-only.
- A build in an image environment runs in user, mount and PID namespaces with the image's root
  file system, `/proc`, `/dev` (a minimal set), the tree at its mount path, the scratch root and
  the host's resolver configuration. No daemon: Docker and Podman are not needed.
- `packages` are installed into a layer of their own on top of the image, by running the image's
  package manager as root inside a user namespace (apt with its sandbox user set to root, dnf,
  apk). With subordinate ids for the agent's user, files keep their owners; without them, all
  files belong to the user, which builds accept [?] task 2.2.
- Images are a base for builds, so their entry points, volumes and users are ignored.

### E4. Toolchains as the agent's user

- Installers built into acola fetch official releases and check them against upstream checksums
  or signatures: rustup (with components and targets), Go, Zig, Node, Bun, a JDK (Eclipse Temurin),
  Maven, Gradle, CMake, Ninja, cross GCC toolchains (Bootlin's for Linux targets), the .NET SDK
  (Microsoft's `dotnet-install` channels, checked against the release's SHA-512 list), Python
  (python-build-standalone through uv), Meson (from PyPI), Swift (swift.org's signed tarballs),
  sbt and Scala (through Coursier), Erlang/OTP and Elixir (prebuilt OTP for the host's system
  where one exists [?], else built from source), the Android SDK command-line tools, and the
  checkers and scanners of tool-integration T9 (golangci-lint, govulncheck, staticcheck, Trivy,
  Grype, Semgrep, gitleaks, ShellCheck, pip-audit, Bandit, SwiftLint) [?] task 3.1.
- `rust@1.83` pins a version; `rust@stable` resolves at `acola env update`.
- Toolchains are installed into the store, never into `~/.cargo` or `~/go`, so they do not clash
  with what the user installed on the host by hand.

### E5. Cross-compilation

`targets` adds, per tool in the tree (tool-integration T3), what building for that target needs:

| Tool | What acola sets up |
|---|---|
| Rust | `rustup target add`; a linker per target: Zig (`zig cc -target`) for Linux, musl and FreeBSD targets, or a cross GCC; `CARGO_TARGET_<TRIPLE>_LINKER` |
| Go | nothing for pure Go (`GOOS`, `GOARCH`); for cgo, `CC` as `zig cc -target` |
| C/C++ with CMake | a toolchain file per target, `$ACOLA_ENV/cmake/<target>.cmake`, passed as `CMAKE_TOOLCHAIN_FILE` when the user asks for that target |
| C/C++ with Make | `CC`, `CXX`, `AR`, `RANLIB` and `CROSS_COMPILE` for the target in `$ACOLA_ENV/targets/<target>.env` |
| Linux kernel | `ARCH` and `CROSS_COMPILE` from a cross GCC, or `LLVM=1` with clang from the environment |
| FreeBSD src | LLVM tools for `tools/build/make.py` (`--cross-bindir`) |
| Maven, Gradle | nothing: the JVM is the target |
| Bun | `bun build --compile --target=bun-<os>-<arch>` needs no toolchain; native modules as for npm |
| .NET | nothing for framework-dependent builds; `-r <rid>` (`linux-arm64`, `osx-arm64`, `win-x64`) for self-contained builds and the apphost, with runtime packs from NuGet; `EnableWindowsTargeting` for Windows Forms and WPF projects; NativeAOT only for the host's own system, other architectures with the target's sysroot and clang [?] task 4.1 |
| Python | wheels for other targets: Rust extensions with `maturin build --zig --target`; C extensions in manylinux or musllinux images (E3) for Linux targets; macOS and Windows wheels of C extensions are out of reach |
| Zig | `-Dtarget=` alone; Zig carries its libc headers |
| SwiftPM | Linux targets through the Static Linux SDK (`swift sdk install`, then `--swift-sdk <triple>`); Apple platforms need a macOS host |
| sbt, Mix | nothing: the JVM and the BEAM are the targets; a Mix release with ERTS for another target needs that target's OTP |
| npm | native modules for another target: `npm_config_arch` and `npm_config_platform` with the target's compilers [?] task 4.3 |

- Sysroots: Zig carries its own libc headers for glibc and musl targets; a Debian image provides
  others as multiarch packages (`libssl-dev:arm64`).
- `acola --target aarch64-unknown-linux-gnu -- cargo build` sets the target's variables for one
  build; the tools' own flags (`--target`, `-DCMAKE_TOOLCHAIN_FILE`) work as usual.
- When a project's configuration (not the command line, which T11 never overrides) pins a
  target the host cannot run, unless it sets `[test] target = "pinned"`,
  tool-integration T11 builds its unit tests for the build host's own target, with the host's
  default toolchain and none of the pinned target's settings from here; T11's table says what it
  sets per tool. It needs no `targets` entry.

### E6. The store

- `~/.acola/env/` of the agent's user: images, package layers and toolchains by content id, and
  environments as manifests that point at them. Files are read-only once installed. Two
  environments that share a toolchain share its files.
- An install runs once per environment id; concurrent builds wait for it. A failed install leaves
  nothing that a later build would use.
- Unused environments are removed after 30 days (est.); `acola env gc HOST` removes them now.
  Size counts against the host's limits on servers (server-mode D3).
- Persistent mode keeps a session's environment mounted between builds.

### E7. Servers and the agent's user

- In one-shot and persistent modes, the agent's user is the user's own account on the host:
  environments are installed as that user.
- On a server, the server installs environments into its store (`~/.acola/server/env/`),
  mounted read-only into every client's sessions. A client's declaration resolves to the same
  environment id as another client's identical one, so they share it: environments hold public
  software only, never tree content. The installer runs in a session holder of its own, never
  inside a client's build.

### E8. Easy to use

- `acola env add <item>` (`rust`, `go`, `zig`, `node@22`, `target aarch64-linux`, `package
  libssl-dev`) edits `.acola.toml`; `acola env show HOST` prints the resolved environment and
  whether it is installed; `acola env install HOST` installs ahead of a build.
- `native/examples/cross/` has one project per tool and target pair (Rust, Go with cgo, C with
  CMake, C with Make, the Linux kernel for arm64, a FreeBSD kernel), each with its `.acola.toml`
  and the one command that builds it.

## Risks / Trade-offs

- [Image environments are Linux-only] → hosts say so before the build (E2); pkgsrc and toolchains
  cover the other hosts.
- [Unprivileged user namespaces restricted (Ubuntu 24.04's AppArmor default)] → the same check and
  message as for the tree mount (project-requirements, platform-support).
- [Supply chain: images, packages and toolchains from the internet] → digests and checksums
  verified, versions pinned in `.acola.lock`, installs never as root.
- [Disk use] → shared content, garbage collection, server limits.
- [pkgsrc builds from source] → slow first installs; shared by every tree of the user.

## Migration Plan

- After native-protocol's M1: E1, E3, E4, E5 for Rust, Go and C/C++, E6, E8 on Linux (groups 1–4).
- Server sharing (E7) after server-mode; pkgsrc and other hosts later (group 5).

## Open Questions

- Should a project be able to name an image by a Dockerfile, built without root?
