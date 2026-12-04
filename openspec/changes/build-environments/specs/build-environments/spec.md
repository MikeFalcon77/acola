## ADDED Requirements

### Requirement: Declared environment
A project SHALL be able to declare its build environment in `.rbuild.toml`: a base, OS packages,
toolchains and cross targets. rbuild SHALL install it on first use, reuse it for later builds with
the same declaration, and pin the resolved versions in `.rbuild.lock`.

#### Scenario: First and second build
- **WHEN** a project declares `toolchains = ["rust@1.83"]` and builds twice on builder
- **THEN** the first build installs the toolchain and uses it, the second installs nothing, and
  `.rbuild.lock` names the installed version

### Requirement: No root, nothing system-wide
Environments SHALL be installed without root, as the user who runs the agent or the server, and
only under that user's rbuild directory or the server's. rbuild SHALL NOT change anything else on
the host.

#### Scenario: Files outside the store
- **WHEN** an environment with an image base, three packages and two toolchains is installed on
  builder
- **THEN** no file outside `~/.rbuild/` changed, and no process ran as root

### Requirement: OS packages in a unified environment
On Linux hosts, an environment SHALL be able to use an OCI image as its root file system and to
add the image's distribution packages to it, without root and without a container daemon. On
other hosts, rbuild SHALL use an unprivileged provider or report the packages it cannot provide.

#### Scenario: Headers from a package
- **WHEN** a C project that includes `openssl/ssl.h` declares
  `base = "image:docker.io/library/debian:bookworm"` and `packages = ["libssl-dev"]`
- **THEN** it builds on builder, which has no OpenSSL headers installed

#### Scenario: Host that cannot provide a base
- **WHEN** the same declaration is used against a FreeBSD host
- **THEN** rbuild exits before the build, naming the image base and the providers that host has

### Requirement: Cross-compilation
An environment with `targets` SHALL let Rust, Go (with cgo), C/C++ with CMake or Make, the Linux
kernel and FreeBSD sources build for each declared target with the tool's usual commands, without
the user installing cross toolchains.

#### Scenario: Rust for arm64 Linux
- **WHEN** a Rust project declares `targets = ["aarch64-unknown-linux-gnu"]` and runs
  `cargo build --target aarch64-unknown-linux-gnu` through rbuild on builder
- **THEN** the build succeeds, and `file` reports an ARM aarch64 executable in the local tree

#### Scenario: CMake with a toolchain file
- **WHEN** a CMake project builds for `aarch64-linux-gnu` with the toolchain file the environment
  provides
- **THEN** the build succeeds, and the executable is for aarch64

#### Scenario: Kernel for arm64
- **WHEN** a Linux kernel tree builds `ARCH=arm64 defconfig Image` through rbuild with a
  declared `aarch64-linux-gnu` target
- **THEN** the fetched `Image` is an arm64 kernel image

### Requirement: Shared on servers
On a shared server, environments SHALL be installed by the server's account and SHALL be read-only
to tenants; identical declarations of different tenants SHALL share one installation.

#### Scenario: Two tenants, one toolchain
- **WHEN** two tenants declare `toolchains = ["go@1.23"]` on one server
- **THEN** the toolchain is installed once, and a build of either tenant cannot write to it

### Requirement: Examples that work as written
`native/examples/cross/` SHALL hold an example per supported tool and target, each with its
`.rbuild.toml` and the one command that builds it, and each SHALL build as written.

#### Scenario: Every example
- **WHEN** CI runs every cross example against builder
- **THEN** each builds, and its artifact is for the example's target
