# Design: tool integration

Marks: **[v]** checked, with how and when; **[?]** still to check, with the task that checks it.
Numbers marked "est." are estimates to be replaced by measurements.

## Context

`rbuild HOST -- CMD` already runs any command against the local tree (native-protocol). What it
lacks is knowledge of the tools: which of their outputs are worth sending back, which belong in a
host cache, and how to make the switch between local and remote builds one setting. The tree's id,
mount path and scratch directories persist per tree (native-protocol D24, D25).

**Goals:** no change to a project for the common tools; one environment variable to switch; large
source trees work.

**Non-Goals:**

- Splitting one build into steps across machines (distcc's model); rbuild moves the whole build.
- Interactive commands (`make menuconfig`): standard input is empty (native-protocol D21).
- Installing tools on the host: that is change build-environments.

## Decisions

### T1. Unmodified builds

- `rbuild HOST -- CMD` runs the project's own command on the host, in the tree root found by
  native-protocol D24, in the subdirectory the user is in. No wrapper scripts, no build-file
  changes, no compiler wrappers.
- What a tool needs from the host (compilers, `cargo`, `mvn`, headers) comes from the host or from
  a build environment (build-environments). rbuild names a missing tool before the build starts
  when a preset knows it (`cargo` for a Cargo tree).

### T2. The switch: shims on PATH

- `rbuild shims` installs symlinks to `rbuild` named `cargo`, `go`, `make`, `gmake`, `cmake`,
  `ninja`, `mvn`, `gradle`, `npm`, `npx`, `yarn`, `pnpm`, `bun` and `bunx`, and the checkers and scanners of T9,
  in its shim directory and prints the
  line that puts it first in PATH. ccache's masquerade directory works the same way.
- A shim run with `RBUILD_HOST` set (or `host` in the tree's `.rbuild.toml` and `RBUILD=1`) runs
  the same command on that host, as `rbuild $RBUILD_HOST -- <tool> <args>`. Without it, the shim
  runs the next tool of that name on PATH, locally, so leaving the directory on PATH costs nothing.
- Subcommands that only answer a question about the project (`cargo metadata`, `go list`, `npm
  view`) run locally by default; the list is in the configuration. Checks that use CPU (`cargo
  check`, `cargo clippy`, `go vet`) run remotely, as builds do (T9).
- No recursion: inside a remote build the shim directory is not on PATH, and a shim never calls
  itself (it skips its own directory when it looks up the next tool).
- Rejected: a per-compiler switch (`CC="rbuild cc"`). That is distcc's model, compile steps
  moved one by one, which the project does not do (project-requirements P6); it would also not
  cover Cargo, Go, Maven or npm.

### T3. Presets

A preset is detected from files in the tree root and gives defaults; `.rbuild.toml` overrides
every item, and `.rbuild-scratch` keeps working.

| Preset | Detected by | Scratch (stays on the host) | Comes back | Host caches |
|---|---|---|---|---|
| Cargo | `Cargo.toml` | `target/` | executables and libraries directly in `target/<profile>/` and `target/<triple>/<profile>/` | `~/.cargo` |
| Go | `go.mod` | none | what the build writes into the tree | `GOCACHE`, `GOMODCACHE` |
| Make | `Makefile` | none | what the build writes | — |
| CMake | `CMakeLists.txt` | the build directory (`build/`, `cmake-build-*`) | executables, libraries, `compile_commands.json` (T5) | — |
| Maven | `pom.xml` | `target/` in each module | `*.jar`, `*.war` and `*.ear` in `target/` | `~/.m2` |
| Gradle | `build.gradle`, `build.gradle.kts` | `.gradle/`, `build/` | `build/libs/`, `build/distributions/` | `~/.gradle` |
| npm, yarn, pnpm | `package.json` | `node_modules/` | everything else the build writes (`dist/`, `build/`) | the tool's cache |
| Bun | `bun.lock` or `bun.lockb` (before `package.json`'s preset) | `node_modules/` | everything else the build writes, including `bun build --compile` executables | `~/.bun/install/cache` |
| .NET (C#, F#) | `*.sln`, `*.slnx`, `*.csproj`, `*.fsproj`, `global.json` | `obj/` in each project | `bin/` in each project; `dotnet publish` output | `~/.nuget/packages` |
| Python (uv, pip, Poetry, Hatch, PDM; maturin, scikit-build-core, setuptools extensions) | `pyproject.toml`, `setup.py` | `.venv/`, `build/`, `.tox/`, `.nox/`; bytecode under scratch through `PYTHONPYCACHEPREFIX` | `dist/` (wheels, sdists) | `~/.cache/uv`, `~/.cache/pip` |
| Meson | `meson.build` | the build directory (`build/`, `builddir/`), `subprojects/packagecache/` | executables, libraries, `compile_commands.json` (T5) | — |
| Zig | `build.zig` | `.zig-cache/` | `zig-out/` | `~/.cache/zig` |
| SwiftPM | `Package.swift` | `.build/` | products named in `fetch` (default: the executables of `.build/release/` and `.build/debug/`) | `~/.cache/org.swift.swiftpm` |
| sbt (Scala) | `build.sbt` | `target/` and `project/target/` in each module | `*.jar` in `target/scala-*/` | `~/.ivy2`, `~/.cache/coursier`, `~/.sbt` |
| Mix (Elixir), rebar3 (Erlang) | `mix.exs`, `rebar.config` | `_build/`, `deps/` | releases in `_build/<env>/rel/` | `~/.hex`, `~/.mix`, `~/.cache/rebar3` |
| Linux kernel | `Kbuild` and `MAINTAINERS` | `$RBUILD_SCRATCH/linux` as `KBUILD_OUTPUT` | the images named in `fetch` (default: `arch/*/boot/*Image`) | — |
| FreeBSD src | `Makefile.inc1` and `sys/conf` | `$RBUILD_SCRATCH/obj` as `MAKEOBJDIRPREFIX` | the files named in `fetch` | — |

- Presets that point a tool at the scratch directory do it through variables the tool reads
  (`KBUILD_OUTPUT`, `MAKEOBJDIRPREFIX`), never by changing its command line.
- Host caches are the host user's own (`~/.cargo/registry`, `~/.m2`); they are not tree content
  and are shared by the user's trees, as on a local machine.
- Several presets can apply (a Cargo workspace with a `Makefile`); their scratch and fetch rules
  add up.
- .NET: MSBuild's worker nodes and the Roslyn compiler server (`VBCSCompiler`) outlive a build. In
  one-shot mode the preset sets `MSBUILDDISABLENODEREUSE=1` and `UseSharedCompilation=false`
  (MSBuild reads environment variables as properties), so nothing is left running; in persistent
  mode they stay as kept processes (persistent-mode `keep_processes`) and warm builds reuse them.
  `PathMap` maps the mount path to the local one in PDBs and `CallerFilePath` (T5). The apphost in
  `bin/` is built for the host; `-r osx-arm64` builds one for the local machine
  (build-environments E5).
- Python: a `.venv` made on the host holds the host's paths and binaries, so it stays there as
  scratch; the editor keeps its own local environment. Extensions built in place
  (`pip install -e .`, `maturin develop`) are host binaries; wheels for the local machine come
  from targets (build-environments E5).
- Without a preset yet, configured in `.rbuild.toml` until users ask for one: Android (Gradle with
  the Android SDK from a build environment), Haskell (cabal's `dist-newstyle/`, stack's
  `.stack-work/`), OCaml (dune's `_build/`), Dart and Flutter (`.dart_tool/`, `build/`), and Bazel
  (unchanged; its output base is in the host user's cache, so outputs come back through fetch
  rules).

### T4. The persistent scratch directory

- Each tree has one scratch root on the host, `~/.rbuild/work/<tree id>/scratch/`, kept between
  sessions until the tree's host state expires (native-protocol D24). The build gets its path as
  `RBUILD_SCRATCH`.
- In-tree scratch paths (`target/`, `node_modules/`) are directories under it, mounted at their
  place in the tree (native-protocol D23). Out-of-tree outputs (a kernel's output directory,
  FreeBSD's object tree, a CMake `-B` directory outside the tree) go under it by preset or by the
  user's variables.
- Fetch rules copy chosen files from scratch into the local tree after the build, before rbuild
  exits, as other results are (native-protocol D13):
  `fetch = [{ from = "linux/arch/x86/boot/bzImage", to = "out/" }]`, paths relative to the
  scratch root. A fetched file that did not change since the last fetch is not sent again.
- `rbuild --clean-scratch [HOST]` empties a tree's scratch root.

### T10. Where scratch is stored

Scratch holds outputs (object files, `node_modules/`), and outputs can hold source text. The
setting `scratch_store` per host or tree picks the store:

| Store | Who can read it | Kept between sessions | Cost |
|---|---|---|---|
| `disk` (default) | the user; root; anyone with the disk, its backups or snapshots | yes | none |
| `encrypted` | the user and root, only while a session of the tree runs; ciphertext at rest | yes | the file system's inline encryption, a few percent of CPU (est.) [?] not measurable on builder until root turns `encrypt` on |
| `tmpfs` | the session's processes and root, while the session runs; gone after | no: incremental builds start cold | RAM (a Rust `target/` reaches several GiB), counted against the session's memory limit |

- `encrypted` on Linux uses fscrypt (ext4 and f2fs) with a v2 policy on the tree's scratch root.
  The key is derived from the tree key (native-protocol D11), which only the client holds; the
  agent adds it to the file system's keyring when the tree's first session starts
  (`FS_IOC_ADD_ENCRYPTION_KEY`, no root for v2 policies) and removes it when the last one ends,
  after its processes have ended; a persistent session lasts until its idle limit
  (persistent-mode D9), so an edit-build loop keeps the scratch cache warm. File
  contents and names are then ciphertext on disk. It needs the file system's `encrypt` feature,
  which root turns on once (`tune2fs -O encrypt`); `rbuild --explain` names that step when it is
  missing. XFS and btrfs have no fscrypt [?] (builder has only ext4 mounted; to check where they
  are).
- [v] builder, 2026-12-04, read-only (task 1.3): the root file system, which holds `/home` and
  `/tmp`, is ext4 (`findmnt`); the kernel (Ubuntu 22.04's 6.8,
  `CONFIG_FS_ENCRYPTION=y`) supports fscrypt (`/sys/fs/ext4/features/encryption` reads
  `supported`), but the file system's `encrypt` feature is off: `FS_IOC_GET_ENCRYPTION_POLICY_EX`
  on a new directory and `FS_IOC_ADD_ENCRYPTION_KEY` with a v2 key both fail with `EOPNOTSUPP`,
  which ext4 returns only without the feature; the key was not added. Mount options do not show
  the feature, and `tune2fs -l` is not readable (the device is `root:disk 0660`). So the user
  cannot add a v2 key on builder and `encrypted` falls back. To turn it on, root runs
  `tune2fs -O encrypt <device>` once; the cost against plain scratch is measured then.
- On macOS hosts, `encrypted` is an encrypted sparse disk image (`hdiutil create -encryption`,
  attached by the user without root) with the key passed on standard input. On FreeBSD, a ZFS
  dataset with native encryption, if root has delegated `create`, `mount` and `load-key` to the
  user (`zfs allow`) [?] task 5.2.
- No store that rbuild can make hides files from root on the same host: root can read the build's
  memory, enter its namespaces and read the key from the kernel's keyring while the session runs.
  Hiding a build from the host's root and hypervisor takes a confidential VM (AMD SEV-SNP, Intel
  TDX) as the build host, checked by remote attestation; that is a later option
  (project-requirements P4), not a store.
- `tmpfs` is mounted inside the session's user and mount namespaces: it is in no other mount
  table and no path reaches it, not even from the user's own processes outside the session (the
  PID namespace and Yama keep them from `/proc/<pid>/root`). It needs no root.
- tmpfs has no encryption of its own; at rest it is exposed only through swap, which the agent
  checks (project-requirements P4).
- A work directory on a dm-crypt volume (LUKS, made and unlocked by root) is ciphertext only while
  the volume is off; it stacks with `encrypted`. One probe, used by `rbuild --explain` and
  `rbuild-server check`, reports fscrypt support on the work directory's file system and dm-crypt
  under it (project-requirements P4's `CRYPT-` check).
- Where `encrypted` cannot be set up, rbuild falls back to the store named in
  `scratch_store_fallback` (default `disk`) and prints one line saying so.

### T5. Paths in outputs

- The build sees the tree at its mount path on the host, so absolute paths in outputs name that
  path. `compile_commands.json` that comes back has the mount path replaced by the local root, so
  editors and clangd find the files. No other file is rewritten: rewriting bytes of arbitrary
  outputs would change them.
- On Linux hosts, `same_path = true` mounts the tree at the local machine's path: the agent builds
  a private root of bind mounts of the host's top-level directories, adds the local path's missing
  parents on a tmpfs, and pivots into it, all inside the build's user and mount namespaces.
  Debug information and error messages then name local paths. A local path that collides with a
  host directory (`/usr/...`) is refused.
- [v] builder, 2026-12-04 (task 1.2): works without root. As the unprivileged host user, `unshare -Urm` (no
  sudo; `kernel.apparmor_restrict_unprivileged_userns = 0`), then: a tmpfs mounted on a directory
  under `/tmp`; for each top-level entry of `/`, a directory with `mount --rbind` (`/proc`,
  `/sys`, `/dev`, `/root` and `/lost+found` included) or the same symlink (`/bin -> usr/bin`);
  `/Users/user/work/x` created on the tmpfs with a tree bind-mounted there; `pivot_root . .old`
  and `umount -l /.old`. Inside, the working directory is `/Users/user/work/x`, the tree reads and
  writes (a file written there was on the host's directory afterwards), `/usr` and `/proc` work,
  and `cc` compiles and runs a program from `/tmp`. The host's `/` got no `/Users`; the mounts
  ended with the namespace and the directory under `/tmp` was removed. Inside, the user is uid 0
  of the namespace, mapped to the host user.
- Elsewhere, C, C++ and Rust users can map paths themselves (`-ffile-prefix-map`,
  `--remap-path-prefix`); the examples show how.

### T6. Large source trees

- Case: the Linux kernel has names that differ only in case
  (`include/uapi/linux/netfilter/xt_CONNMARK.h` and `xt_connmark.h`), so on macOS its tree must be
  on a case-sensitive volume. With the Linux kernel or FreeBSD src preset on a case-insensitive
  volume, rbuild stops before the build and says how to make a case-sensitive APFS volume.
- Linux kernel: `make` with `KBUILD_OUTPUT` in scratch, so the source tree stays clean (Kbuild
  refuses an out-of-tree build when the source tree has a `.config`). The configuration lives in
  the output directory: `make defconfig`, `make olddefconfig` with a `.config` copied there by a
  fetch rule in reverse (`push = [{ from = "kernel.config", to = "linux/.config" }]`), or a
  `KCONFIG_CONFIG` file in the tree. Cross builds use `ARCH` and `CROSS_COMPILE` or `LLVM=1` from a
  build environment (build-environments E5).
- FreeBSD: on a FreeBSD host, `make buildworld buildkernel` with `MAKEOBJDIRPREFIX` in scratch. On
  Linux and macOS hosts, FreeBSD's own cross-build path, `tools/build/make.py`, with LLVM from a
  build environment [?] task 4.3. Installing goes to a staging root with `-DNO_ROOT` and a
  metadata log, never to the host's `/`.
- Scale: about 80,000 files (Linux) and 100,000 (FreeBSD src) [?] task 4.1; a first build reads
  tens of thousands of headers. Metadata cache, kept outputs and predictive push
  (native-protocol M2–M4) carry these builds; symlinks and hard links in the trees pass as such.

### T7. `rbuild init` and `--explain`

- `rbuild init` detects presets and writes a commented `.rbuild.toml` with the host, scratch,
  fetch and environment entries that apply, each commented out where the default is right.
- `rbuild --explain [HOST]` prints, for the build it would run: the tree root and id, presets,
  scratch and fetch rules, the environment (build-environments), and which shim or command runs.

### T8. Examples

- `native/examples/<tool>/` holds a small project per preset and per cross target, each with the
  one command that builds it. They are the integration tests: CI runs every example against the
  test host.

### T9. Checks and scans

- Linters, type checkers and security scanners use CPU for every file they read and write little:
  text, an exit code, sometimes a report file. They move to a host as builds do, through the same
  shims and `RBUILD_HOST` (T2), with no change to how they are called.

| Tool | Reached through | Kept on the host | Comes back |
|---|---|---|---|
| `go vet`, golangci-lint, staticcheck | `go` shim; `golangci-lint`, `staticcheck` shims | Go caches, golangci-lint's cache in the host user's home | output, report files |
| govulncheck | `govulncheck` shim | module cache, vulnerability database | output, `-format sarif` or `json` files |
| `cargo check`, `cargo clippy`, cargo-audit, cargo-deny | `cargo` shim | `target/` (scratch), advisory database | output |
| tsc (`--noEmit`), ESLint, `bun test` | `npx`, `npm`, `bunx`, `bun`, `tsc` and `eslint` shims | `node_modules/` (scratch), ESLint's cache in scratch | output, report files |
| mypy, Ruff, Pylint | `mypy`, `ruff`, `pylint` shims | `.mypy_cache/`, `.ruff_cache/` as scratch | output |
| `dotnet format --verify-no-changes`, Roslyn analyzers, `dotnet list package --vulnerable` | `dotnet` shim | `obj/` (scratch), NuGet caches | output, SARIF from `-p:ErrorLog=` |
| pytest, pip-audit, Bandit | `uv` shim (`uv run`), `pytest`, `pip-audit` and `bandit` shims | `.pytest_cache/` as scratch | output, JUnit XML and JSON reports |
| Credo, Dialyzer | `mix` shim | `_build/` with Dialyzer's PLTs (scratch) | output |
| clang-tidy, cppcheck | `clang-tidy`, `cppcheck` shims | the build directory with the host's `compile_commands.json` | output, fix files |
| Trivy, Grype, Semgrep, gitleaks, ShellCheck, hadolint | a shim each | vulnerability and rule databases in the host user's cache | output, SARIF and JSON reports |

- A report file the tool writes into the tree (`-o report.sarif`) comes back as any output does;
  paths inside it name the mount path unless `same_path` is on (T5), and rbuild rewrites the mount
  prefix in SARIF reports as it does in `compile_commands.json`.
- Exit codes and both output streams pass through unchanged (native-protocol D21), so git hooks,
  `pre-commit`, Makefile targets and CI scripts that call these tools keep working; they inherit
  PATH and so the shims.
- Scanners read every file of the tree. Without persistent mode each run reads the tree's content
  over the link again, since sources are not kept on the host's disk (native-protocol D25);
  persistent mode keeps it in RAM between runs (persistent-mode D4). `rbuild --explain` says which
  applies.
- Databases (Trivy's, Grype's, govulncheck's) are fetched by the host, so the local machine never
  downloads them.
- Language servers stay local: an editor needs answers within milliseconds.
- The tools come from the host or a build environment (build-environments E4).
- Examples: `native/examples/checks/` runs golangci-lint and govulncheck on a Go project, clippy
  and cargo-audit on a Rust project, tsc and ESLint on a TypeScript project, mypy and Ruff on a
  Python project, clang-tidy on a CMake project, and Trivy and Semgrep on a whole tree, each with
  the one command that runs it.

## Risks / Trade-offs

- [A preset guesses wrong (an artifact kept on the host, or a huge directory sent back)] →
  `--explain` shows it, `.rbuild.toml` overrides it, and statistics name the largest results.
- [Shims shadow local tools] → without `RBUILD_HOST` they run the local tool; `rbuild shims
  --remove` takes them out.
- [`same_path` builds a private root on Linux only] → elsewhere paths differ; the examples show
  path-mapping flags.
- [Kernel builds on a 2-CPU host are slow] → the gates measure rbuild against a direct build on the
  same host, not absolute time.

## Migration Plan

- After native-protocol's M1: presets, shims, scratch, fetch, checks and scans, `init`,
  `--explain`, examples (groups 1–3).
- After M4 and build-environments' image provider: large trees (group 4).

## Open Questions

- Should `rbuild shims` also cover `bazel` and `bazelisk`, whose own remote execution users may
  prefer?
