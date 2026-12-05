#!/bin/sh
# Package built binaries as release assets: package.sh linux|macos-x86_64|macos-aarch64 [OUT]
# linux: dist/linux-x86_64/acola (scripts/build-linux.sh) as .tar.gz, .deb and .rpm.
# macos-*: dist/<target>/acola, with dist/linux-x86_64/acola as the agent acola-linux-x86_64
# beside it, as .zip. Writes OUT/acola_<version>_<os>_<arch>.<ext> (default OUT: dist/release).
set -eu
cd "$(dirname "$0")/.."
target=${1:?usage: package.sh linux|macos-x86_64|macos-aarch64 [OUT]}
out=${2:-dist/release}
version=$(scripts/version.sh)
# dpkg and rpm sort X.Y.Z~rcN before X.Y.Z; they reject or misorder "-".
pkg_version=$(printf '%s' "$version" | sed 's/-/~/')
mkdir -p "$out"
out=$(cd "$out" && pwd)
case $target in
  linux)
    name=acola_${version}_linux_x86_64
    stage=dist/stage/$name
    rm -rf "$stage" && mkdir -p "$stage"
    cp dist/linux-x86_64/acola README.md "$stage/"
    tar -C dist/stage -czf "$out/$name.tar.gz" "$name"
    cargo deb -p acola --no-build --no-strip --deb-version "$pkg_version" -o "$out/$name.deb"
    cargo generate-rpm -p crates/acola -s "version = \"$pkg_version\"" -o "$out/$name.rpm"
    ;;
  macos-x86_64|macos-aarch64)
    name=acola_${version}_macos_${target#macos-}
    stage=dist/stage/$name
    rm -rf "$stage" && mkdir -p "$stage"
    cp "dist/$target/acola" README.md "$stage/"
    cp dist/linux-x86_64/acola "$stage/acola-linux-x86_64"
    (cd dist/stage && rm -f "$out/$name.zip" && zip -qr "$out/$name.zip" "$name")
    ;;
  *) echo "package.sh: unknown target $target" >&2; exit 64 ;;
esac
ls -l "$out"
