#!/bin/sh
# Package built binaries as release assets: package.sh TARGET [OUT]
# TARGET is linux-x86_64, linux-aarch64, macos-x86_64 or macos-aarch64. Every archive carries the
# Linux agents for the other architectures as acola-linux-<arch> beside acola, so
# `acola --install` finds the one a host needs; Linux binaries come from scripts/build-linux.sh in
# dist/linux-<arch>/acola. linux-*: .tar.gz, plus .deb and .rpm for the machine's own
# architecture. macos-*: .zip. Writes OUT/acola_<version>_<os>_<arch>.<ext> (default OUT:
# dist/release).
set -eu
cd "$(dirname "$0")/.."
target=${1:?usage: package.sh linux-x86_64|linux-aarch64|macos-x86_64|macos-aarch64 [OUT]}
out=${2:-dist/release}
case $target in
  linux-x86_64|linux-aarch64|macos-x86_64|macos-aarch64) ;;
  *) echo "package.sh: unknown target $target" >&2; exit 64 ;;
esac
version=$(scripts/version.sh)
# dpkg and rpm sort X.Y.Z~rcN before X.Y.Z; they reject or misorder "-".
pkg_version=$(printf '%s' "$version" | sed 's/-/~/')
os=${target%-*} arch=${target#*-}
name=acola_${version}_${os}_${arch}
stage=dist/stage/$name
mkdir -p "$out"
out=$(cd "$out" && pwd)
rm -rf "$stage" && mkdir -p "$stage"
cp "dist/$target/acola" README.md LICENSE "$stage/"
for a in x86_64 aarch64; do
  [ "$target" = "linux-$a" ] || cp "dist/linux-$a/acola" "$stage/acola-linux-$a"
done
chmod 755 "$stage"/acola*
case $os in
  linux)
    tar -C dist/stage -czf "$out/$name.tar.gz" "$name"
    # The packages hold dist/pkg/acola (Cargo.toml's metadata) for the machine's architecture.
    [ "$arch" = "$(uname -m)" ] || { echo "package.sh: .deb and .rpm for $arch need a $arch machine" >&2; exit 1; }
    mkdir -p dist/pkg && cp "dist/$target/acola" dist/pkg/acola
    cargo deb -p acola --no-build --no-strip --deb-version "$pkg_version" -o "$out/$name.deb"
    cargo generate-rpm -p crates/acola -s "version = \"$pkg_version\"" -o "$out/$name.rpm"
    ;;
  macos) (cd dist/stage && rm -f "$out/$name.zip" && zip -qr "$out/$name.zip" "$name") ;;
esac
ls -l "$out"
