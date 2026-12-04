#!/bin/sh
# Build a static musl rbuild for Linux in a container: build-linux.sh [x86_64|aarch64] [cargo args]
# The architecture that is not the machine's own runs emulated, several times slower.
set -eu
arch=${1:-x86_64}; [ $# -gt 0 ] && shift
case $arch in
  x86_64) platform=linux/amd64 ;;
  aarch64) platform=linux/arm64 ;;
  *) echo "usage: build-linux.sh [x86_64|aarch64] [cargo args]" >&2; exit 64 ;;
esac
root=$(cd "$(dirname "$0")/.." && pwd)
exec docker run --rm --platform "$platform" \
  -v "$root:/src" -w /src \
  -v rbuild-cargo-registry:/usr/local/cargo/registry \
  -v "rbuild-apk-cache-$arch:/etc/apk/cache" \
  -v "rbuild-target-$arch:/target" -e CARGO_TARGET_DIR=/target \
  -e owner="$(id -u):$(id -g)" \
  rust:1-alpine sh -c '
    apk add musl-dev cmake make perl clang >/dev/null &&
    cargo build --release --locked "$@" &&
    mkdir -p dist && cp /target/release/rbuild "dist/rbuild-linux-'"$arch"'" &&
    chown "$owner" dist "dist/rbuild-linux-'"$arch"'"' sh "$@"
