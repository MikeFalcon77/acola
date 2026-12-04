#!/bin/sh
# Build a static musl rbuild for Linux in a container: build-linux.sh [x86_64|aarch64] [cargo args]
set -eu
arch=${1:-x86_64}; [ $# -gt 0 ] && shift
root=$(cd "$(dirname "$0")/.." && pwd)
image=rust:1-alpine
platform=linux/amd64; [ "$arch" = aarch64 ] && platform=linux/arm64
exec docker run --rm --platform "$platform" \
  -v "$root:/src" -w /src \
  -v rbuild-cargo-registry:/usr/local/cargo/registry \
  -v "rbuild-target-$arch:/src/target-linux" \
  -e CARGO_TARGET_DIR=/src/target-linux \
  "$image" sh -c '
    apk add --no-cache musl-dev cmake make perl clang >/dev/null &&
    cargo build --release --locked "$@" &&
    mkdir -p dist && cp target-linux/release/rbuild "dist/rbuild-linux-'"$arch"'"' sh "$@"
