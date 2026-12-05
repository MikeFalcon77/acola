# Build hosts: setup and toolchain layout

How a Linux build host or test VM is prepared for acola, the prototype and the benchmark corpus.
[openspec/config.yaml](../openspec/config.yaml) says which environments exist now.

## VMs

- **Builder VM** and **client VM**: the performance pair, linked by SR-IOV VFs, pinned to whole
  cores on one NUMA node; their shapes are in [tests/bench/BENCHMARKS.md](../tests/bench/BENCHMARKS.md). They run timed
  work only: the corpus, gates and the smoke suite.
- **Development VM** (the development host): [kubevirt/development-vm.yaml](kubevirt/development-vm.yaml),
  16 unpinned vCPUs, 32 GiB, 500 GiB, pod network only. It is for development (building acola,
  unit tests, repros) and for checks that need root in the guest, such as netem; never for timed
  runs.

Reach a VM with `virtctl ssh`, or with an ssh `ProxyCommand` of
`virtctl -n <namespace> port-forward --stdio=true vmi/%h 22`.

## OS setup (VMs, with root)

```sh
sudo apt-get install -y build-essential pkg-config fuse3 libfuse3-dev sshfs git curl iproute2 kmod
# user namespaces for unprivileged netem and mount checks
echo kernel.apparmor_restrict_unprivileged_userns=0 | sudo tee /etc/sysctl.d/60-acola-userns.conf
sudo sysctl --system
```

Only OS packages come from apt. Toolchains never do: remove any apt `rustc`, `cargo`, `golang`,
`nodejs`, `npm` or Python build tools (`python3-maturin`) once the layout below replaces them.
Java, Maven and .NET have no manager in the layout yet and stay apt's.

On a build host without root, only the layout below is installed.

## Toolchain layout

Everything goes in the user's home, under `~/.acola/env`:

| Path | What |
|---|---|
| `~/.acola/env/bin` | the managers and every tool they install; first in `PATH` |
| `~/.acola/env/profile` | environment for the managers, sourced before every build |
| `~/.acola/env/rustup` | rustup's toolchains (`RUSTUP_HOME`); `~/.acola/env` is `CARGO_HOME`, so `cargo install` lands in `bin` |
| `~/.acola/env/go` | g's Go versions (`GOROOT` for g only) |
| `~/.acola/env/gopath`, `~/.acola/env/go-build` | Go's module and build caches |
| `~/.acola/env/n` | n's Node.js versions |
| `~/.acola/env/python`, `~/.acola/env/uv` | uv's Pythons and tools |

`~/.acola/env/profile` is the one place that sets up the toolchains: it puts `~/.acola/env/bin`
first in `PATH` and sets the managers' variables. The agent (`sshfs/acola-agent`, and native
acola) sources it, if it is readable, before every build. Interactive shells source it from one
line at the end of `~/.bashrc`:

```sh
[ -r ~/.acola/env/profile ] && . ~/.acola/env/profile
```

`~/.acola/env/profile`:

```sh
export PATH="$HOME/.acola/env/bin:$PATH"
export RUSTUP_HOME=$HOME/.acola/env/rustup CARGO_HOME=$HOME/.acola/env
export GOPATH=$HOME/.acola/env/gopath GOCACHE=$HOME/.acola/env/go-build
export N_PREFIX=$HOME/.acola/env
export UV_CACHE_DIR=$HOME/.acola/env/uv/cache UV_PYTHON_INSTALL_DIR=$HOME/.acola/env/python UV_PYTHON_BIN_DIR=$HOME/.acola/env/bin
export UV_TOOL_DIR=$HOME/.acola/env/uv/tools UV_TOOL_BIN_DIR=$HOME/.acola/env/bin
```

A host adds its own lines there, such as `ZIG_GLOBAL_CACHE_DIR` where Zig is installed.

Install, with `E=$HOME/.acola/env` and the profile sourced:

```sh
# Rust: rustup
curl -fsSL https://sh.rustup.rs -o rustup-init.sh
CARGO_HOME=$E RUSTUP_HOME=$E/rustup sh rustup-init.sh -y --no-modify-path \
  --profile minimal --default-toolchain <version or stable> -c clippy,rustfmt

# Go: g, always run with these GOPATH and GOROOT (not the profile's GOPATH); it links go and gofmt into $E/bin
curl -fsSLo $E/bin/g https://raw.githubusercontent.com/stefanmaric/g/master/bin/g
chmod 755 $E/bin/g
GOPATH=$E GOROOT=$E/go g install <version or latest>

# Node.js: n (N_PREFIX from the profile)
curl -fsSLo $E/bin/n https://raw.githubusercontent.com/tj/n/master/bin/n
chmod 755 $E/bin/n
n install <version>

# Python: uv, then Pythons and tools through it (dirs from the profile)
curl -fsSL https://astral.sh/uv/install.sh -o uv-install.sh
UV_INSTALL_DIR=$E/bin UV_NO_MODIFY_PATH=1 sh uv-install.sh
uv python install <version> --default
uv tool install maturin==<version>
```

Cross builds for the client's OS and CPU (macOS from a Linux host) need only toolchain pieces,
no acola support: the targets through rustup, Zig as the cross C compiler and linker (through uv,
linked into `bin`), and `cargo-zigbuild` for Cargo. No macOS SDK is needed unless a crate links
Apple frameworks.

```sh
rustup target add x86_64-apple-darwin aarch64-apple-darwin
uv tool install ziglang
ln -sf $E/uv/tools/ziglang/lib/python*/site-packages/ziglang/zig $E/bin/zig
cargo install --locked cargo-zigbuild
cargo zigbuild --release --target x86_64-apple-darwin
GOOS=darwin GOARCH=amd64 go build     # Go needs nothing extra without cgo
```

acola's own binaries are built this way: [scripts/build.sh](../scripts/build.sh).

Pin the versions a project asks for. On the builder VM, keep the corpus's versions, so the times
stay comparable; a version change there is recorded in tests/bench/BENCHMARKS.md. Bun is its release binary:
`curl -fsSL https://bun.sh/install | BUN_INSTALL=$E bash -s bun-v<version>`.

The profile's cache directories are defaults: [tests/bench/baseline.sh](../bench/baseline.sh)
sets its own `CARGO_HOME`, `GOPATH` and `GOCACHE` for each corpus run.
