#!/bin/sh
# Runs on the build host: build in the output dir target/, copy the binary back.
set -eu
cargo build --release
mkdir -p dist
cp target/release/hello-rust dist/
