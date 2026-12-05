#!/bin/sh
# Build acola through acola on a Linux build host: build.sh HOST [linux|macos ...]
# Linux builds natively there; macOS is cross-built with cargo-zigbuild. Each target gets its own
# output directory: dist/linux-x86_64/acola, dist/macos-x86_64/acola, dist/macos-aarch64/acola.
# Cargo's target directory stays on the host, one per local checkout (~/acola/target/<checkout>),
# so only the binaries come back and worktrees never share build state. The host needs the
# toolchain layout of hosts/README.md: rustup with the darwin targets, zig and cargo-zigbuild.
set -eu
[ $# -ge 1 ] || { echo "usage: build.sh HOST [linux|macos-x86_64|macos-aarch64 ...]" >&2; exit 64; }
host=$1; shift
[ $# -gt 0 ] || set -- linux macos-x86_64
cmds=
for t in "$@"; do
  case $t in
    linux) cmds="$cmds cargo build --release --locked -p acola && mkdir -p dist/linux-x86_64 && cp \$T/release/acola dist/linux-x86_64/acola &&" ;;
    macos-x86_64|macos-aarch64)
      triple=${t#macos-}-apple-darwin
      cmds="$cmds cargo zigbuild --release --locked -p acola --target $triple && mkdir -p dist/$t && cp \$T/$triple/release/acola dist/$t/acola &&" ;;
    *) echo "build.sh: unknown target $t" >&2; exit 64 ;;
  esac
done
cd "$(dirname "$0")/.."
name=$(basename "$(cd .. && pwd -P)")
exec "${ACOLA:-acola}" "$host" -- sh -c '
  [ ! -r "$HOME/.acola/env/profile" ] || . "$HOME/.acola/env/profile"
  PATH=$HOME/.acola/env/bin:$PATH
  T=$HOME/acola/target/$1; export CARGO_TARGET_DIR=$T
  mkdir -p dist &&'"$cmds"' true' build "$name"
