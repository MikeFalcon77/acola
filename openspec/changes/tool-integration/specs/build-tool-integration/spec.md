## ADDED Requirements

### Requirement: Unmodified builds of popular tools
Projects built with Cargo, Go, Make, CMake, Meson, Maven, Gradle, sbt, npm, yarn, pnpm, Bun, .NET,
Python build backends, Zig, SwiftPM or Mix SHALL build with
`acola HOST -- CMD`, where CMD is the project's usual command, without any change to the project.
The artifacts the user needs locally SHALL land in the local tree.

#### Scenario: Example projects
- **WHEN** each example project under `native/examples/` builds with its usual command through
  acola against the build host
- **THEN** every build succeeds, and its artifacts (a binary, a jar, `dist/`) are in the local
  tree

### Requirement: Switch with one variable
With acola's shim directory first in PATH, a supported tool SHALL run on the host named by
`ACOLA_HOST` when that variable is set, and SHALL run the local tool of the same name when it is
not. A shim SHALL NOT call itself.

#### Scenario: Remote with the variable
- **WHEN** `ACOLA_HOST=buildhost cargo build --release` runs in a Cargo project
- **THEN** the build runs on the build host, and the release binary is in the local `target/release/`

#### Scenario: Local without it
- **WHEN** `cargo build` runs in the same shell without `ACOLA_HOST`
- **THEN** the local `cargo` runs, and no connection to a host is made

### Requirement: Checks and scans offloaded
Linters, type checkers and security scanners (such as golangci-lint, govulncheck, clippy, tsc,
ESLint, mypy, clang-tidy, Trivy and Semgrep) SHALL run on the build host through the same switch as
builds, unchanged, and SHALL give the same output, exit code and report files as a local run, with
local paths in SARIF reports.

#### Scenario: Go checks
- **WHEN** `ACOLA_HOST=buildhost golangci-lint run ./...` and `ACOLA_HOST=buildhost govulncheck ./...`
  run in a Go project with one lint finding and one known vulnerable dependency
- **THEN** both report the finding with the local file paths and exit non-zero, as they would
  locally

#### Scenario: Scan report
- **WHEN** `ACOLA_HOST=buildhost trivy fs --format sarif -o trivy.sarif .` runs in a tree
- **THEN** `trivy.sarif` is in the local tree, its locations name local paths, and the local
  machine downloaded no vulnerability database

### Requirement: Scratch and artifacts per tool
For each detected tool, acola SHALL keep the tool's bulky intermediate outputs on the host and
SHALL send back only its artifacts, as its preset defines. A project's `.acola.toml` SHALL be able
to override every preset entry, and `acola --explain` SHALL show what applies.

#### Scenario: Cargo target directory
- **WHEN** a Cargo workspace builds in release mode through acola
- **THEN** `target/release/deps` and `target/release/build` stay on the host, and the workspace's
  binaries are in the local `target/release/`

### Requirement: Persistent scratch directory
Each tree SHALL have one scratch directory on the build host, given to the build as
`ACOLA_SCRATCH`, kept between sessions until the tree's host state expires. Fetch rules SHALL copy
named files from it into the local tree before acola exits.

#### Scenario: Out-of-tree output kept
- **WHEN** a build writes its objects under `$ACOLA_SCRATCH/obj`, and the same build runs again
  with no changes
- **THEN** the second run finds the objects up to date, and fetched files are not sent again

### Requirement: Scratch store
The scratch root SHALL be stored on disk, encrypted on disk with a key derived from the tree key
and loaded only while a session of the tree runs, or in tmpfs, as `scratch_store` says. When the
encrypted store cannot be set up, acola SHALL say so and use `scratch_store_fallback`.

#### Scenario: Encrypted scratch at rest
- **WHEN** a Cargo build with `scratch_store = "encrypted"` ends on a host whose file system
  supports fscrypt
- **THEN** the scratch root's file names and contents are unreadable on the host until the next
  session of that tree starts

#### Scenario: tmpfs scratch
- **WHEN** a session with `scratch_store = "tmpfs"` ends
- **THEN** nothing of its scratch root remains on the host

### Requirement: Local paths in compilation databases
A `compile_commands.json` that comes back SHALL name files by their local paths. On Linux hosts,
`same_path = true` SHALL run the build with the tree at the same absolute path as on the local
machine.

#### Scenario: clangd after a remote CMake build
- **WHEN** a CMake project configured with `CMAKE_EXPORT_COMPILE_COMMANDS=ON` builds through
  acola
- **THEN** every `file` and `directory` entry of the local `compile_commands.json` names a path
  under the local tree root

### Requirement: Linux kernel builds
A Linux kernel tree SHALL build through acola with `make`, with its output directory in the
tree's scratch directory, and its images SHALL match a build of the same commit and configuration
made directly on the host.

#### Scenario: Kernel image
- **WHEN** `make defconfig bzImage` runs through acola in a Linux kernel tree on a case-sensitive
  volume, with `KBUILD_BUILD_TIMESTAMP`, `KBUILD_BUILD_USER` and `KBUILD_BUILD_HOST` fixed
- **THEN** the fetched `bzImage` is byte-identical to one built directly on the host from the same
  commit and settings

#### Scenario: Case-insensitive volume
- **WHEN** a build starts in a Linux kernel tree on a case-insensitive volume
- **THEN** acola exits before the build, naming the volume and how to make a case-sensitive one

### Requirement: FreeBSD builds
A FreeBSD source tree SHALL build its kernel and userland through acola: natively on a FreeBSD
host, and on a Linux host through FreeBSD's `tools/build/make.py`, with the object tree in scratch
and installs only into a staging root.

#### Scenario: Kernel from a Linux host
- **WHEN** `tools/build/make.py TARGET=amd64 TARGET_ARCH=amd64 buildkernel` runs through acola
  against the build host in a FreeBSD source tree
- **THEN** the build succeeds, and the fetched `kernel` file is a FreeBSD amd64 kernel

### Requirement: Easy start
`acola init` SHALL write a `.acola.toml` for the detected tools with every entry explained, and
the project SHALL build with no further setup when the host has the tools.

#### Scenario: New project
- **WHEN** `acola init` runs in a Maven project and the user sets the host
- **THEN** `acola -- mvn package` builds it, and the jar is in the local `target/`
