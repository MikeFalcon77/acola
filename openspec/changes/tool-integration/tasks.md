# Tasks

Needs native-protocol's M1; group 4 needs M4 and build-environments' image provider
(`openspec/reference/project/execution-plan.md`, step S15). Gates run now from an older Intel Mac client
to a Linux build host (`openspec/config.yaml` maps these kinds to what is available); group 5 repeats them elsewhere and blocks no step.

## 1. Groundwork

- [ ] 1.1 Example projects in `native/examples/` for Cargo, Go, Make, CMake, Maven, Gradle, npm, Bun, .NET (a C# solution) and Python (a package with a Rust or C extension), each with its usual command and the artifacts it should leave locally; verify each builds directly on a Linux build host
- [x] 1.2 On a 2-CPU Ubuntu 22.04 build host: a private root of bind mounts plus a tmpfs, pivoted into inside user and mount namespaces, with a macOS-style path such as `/Users/<user>/work/x`; record whether it works without root in design.md T5
- [x] 1.3 On a 2-CPU Ubuntu 22.04 build host, without changing anything: the root file system's type and whether its `encrypt` feature is on (`/sys/fs/ext4/features/encryption`, `tune2fs -l` if readable), whether the user can add a v2 fscrypt key, and the cost of encrypted against plain scratch on a Cargo build if it can; record in design.md T10 with [v], and tell the user what root would have to turn on
  - ext4 with `encrypt` off, so no v2 key and no cost measurement on that host; root would run `tune2fs -O encrypt` (design.md T10)

## 2. Presets, scratch and fetch

- [ ] 2.1 Presets (design.md T3) and `.acola.toml` overrides; verify the "Cargo target directory" scenario and that each example's artifacts, and only those, come back
  - The model exists in `native/crates/acola-tools` (detection, rules, `.acola.toml`, unit tests); not wired into the binary
- [ ] 2.2 The scratch root and `ACOLA_SCRATCH` (T4), in-tree scratch paths from presets and `.acola-scratch`, fetch and push rules, `--clean-scratch`, and the scratch stores of T10; verify the "Out-of-tree output kept" and "Encrypted scratch at rest" scenarios
- [ ] 2.3 Paths (T5): `compile_commands.json` rewriting, and `same_path` on Linux if task 1.2 worked; verify the "clangd after a remote CMake build" scenario

- [ ] 2.4 Presets for Meson, Zig, SwiftPM, sbt and Mix (T3), with an example each and toolchains from a build environment (build-environments E4); time the second corpus set (native-protocol design.md D27) locally on an older Intel Mac client and pin it; verify each example's artifacts, and only those, come back from the build host

## 3. Switch and setup

- [ ] 3.1 Shims (T2): `acola shims`, `ACOLA_HOST`, the local fallthrough, read-only subcommands run locally, no recursion; verify both "Switch with one variable" scenarios and that a shim inside a remote build is not on PATH
- [ ] 3.2 `acola init` and `acola --explain` (T7); verify the "New project" scenario for every example
- [ ] 3.3 Checks and scans (design.md T9): their shims, caches as scratch, SARIF path rewriting, and `native/examples/checks/`; verify the "Go checks" and "Scan report" scenarios, and that every checks example gives the same output and exit code through acola as directly on the build host
- [ ] 3.4 Gate, from an older Intel Mac client to a many-core Linux build host over a WAN link: every example builds through acola and through its shim with the "Example projects" scenario's result, and the corpus's checks (native-protocol design.md D27) run faster through acola than locally on the client (counter: wall time); a second unchanged build of each sends no content in either direction (counter: bytes sent); record in design.md

## 4. Large source trees

- [ ] 4.1 Count files, symlinks, hard links and case collisions in a Linux kernel and a FreeBSD src checkout; record in design.md T6
- [ ] 4.2 Linux kernel preset (T6) with the case check; on a many-core Linux build host (packages from a build environment, or installed by the user), verify the "Kernel image" and "Case-insensitive volume" scenarios, and that an incremental build after one edited `.c` file takes at most 1.5 times as long as the same incremental build run directly on that host (est.; counter: wall time)
- [ ] 4.3 FreeBSD src preset (T6): `tools/build/make.py` with LLVM from a build environment on a many-core Linux build host; verify the "Kernel from a Linux host" scenario, and record the time of `buildkernel` through acola against the same build directly on that host
- [ ] 4.4 `native/README.md`: presets, shims, scratch and fetch, kernel and FreeBSD builds; verify every command runs as written

## 5. Later environments (no step waits for these)

- [ ] 5.1 FreeBSD `buildworld` from a Linux host through `make.py`, on a many-core host; verify it succeeds and record its time against a direct build
- [ ] 5.2 On a FreeBSD build host: `make buildworld buildkernel` natively, and `installworld` with `-DNO_ROOT` into a staging root; verify the "FreeBSD builds" requirement there
- [ ] 5.3 From an Apple Silicon Mac and a modern Intel machine: task 3.4's gate and task 4.2's kernel build
- [ ] 5.4 On a many-core RHEL CoreOS 9 build host, without root: the type of the file system holding the user's home and whether it offers fscrypt; on a host whose file system has `encrypt` on (an ext4 host once root runs `tune2fs -O encrypt`), the cost of encrypted against plain scratch on a Cargo build of `native/examples/cargo` (counter: wall time); record both in design.md T10 with [v]
