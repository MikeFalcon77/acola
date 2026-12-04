#!/bin/sh
# Build a check as a static musl binary for x86-64 Linux in a container, the way
# native/scripts/build-linux.sh builds rbuild, after its unit tests:
# build.sh NAME -> NAME/dist/<binary>-linux-x86_64
set -eu
name=${1:?usage: build.sh NAME}
name=${name%/}
dir=$(cd "$(dirname "$0")/$name" && pwd)
bin=$(sed -n 's/^name = "\(.*\)"/\1/p' "$dir/Cargo.toml" | head -n 1)
exec docker run --rm --platform linux/amd64 \
  -v "$dir:/src" -w /src \
  -v rbuild-cargo-registry:/usr/local/cargo/registry \
  -v "rbuild-target-check-$name:/target" -e CARGO_TARGET_DIR=/target \
  -e owner="$(id -u):$(id -g)" \
  rust:1-alpine sh -c '
    apk add --no-cache musl-dev >/dev/null &&
    cargo test --release --locked -q &&
    cargo build --release --locked &&
    mkdir -p dist && cp "/target/release/$1" "dist/$1-linux-x86_64" &&
    chown "$owner" dist "dist/$1-linux-x86_64"' sh "$bin"
