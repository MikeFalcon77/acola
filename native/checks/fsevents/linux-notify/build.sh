#!/bin/sh
# Build a static musl notify-check into dist/, as native/scripts/build-linux.sh does for rbuild.
set -eu
cd "$(dirname "$0")"
exec docker run --rm --platform linux/amd64 -v "$PWD:/src" -w /src \
  -v rbuild-cargo-registry:/usr/local/cargo/registry \
  -v rbuild-notify-check-target:/src/target-linux -e CARGO_TARGET_DIR=/src/target-linux \
  rust:1-alpine sh -c '
    apk add --no-cache musl-dev >/dev/null &&
    cargo build --release --locked &&
    mkdir -p dist && cp target-linux/release/notify-check dist/'
