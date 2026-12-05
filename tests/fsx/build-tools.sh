#!/bin/sh
# Build the file-system test tools from source: build-tools.sh OUT
# pjdfstest, and fsx and fsstress from xfstests, at the commits of the 2026-12-05 run (FSX.md).
# None of them is packaged in Ubuntu. Writes OUT/bin/{fsx,fsstress} and OUT/pjdfstest/ (the
# binary beside its tests, where they look for it; run with `prove -r OUT/pjdfstest/tests`). Build dependencies (Ubuntu): build-essential autoconf automake
# libtool-bin pkg-config xfslibs-dev uuid-dev libattr1-dev libacl1-dev libaio-dev liburing-dev
# libgdbm-dev libcap-dev.
set -eu
PJDFSTEST=85a8aea9e685999ef0540392fd80535f873d7ff7
XFSTESTS=d07dca72d2455f4ba8c660ad4c008541ccccb707
out=${1:?usage: build-tools.sh OUT}
mkdir -p "$out/bin"
out=$(cd "$out" && pwd)
src=$(mktemp -d)
trap 'rm -rf "$src"' EXIT

fetch() { # fetch DIR URL COMMIT
	git init -q "$1" && git -C "$1" fetch -q --depth 1 "$2" "$3" && git -C "$1" checkout -q FETCH_HEAD
}

fetch "$src/pjdfstest" https://github.com/pjd/pjdfstest "$PJDFSTEST"
(cd "$src/pjdfstest" && autoreconf -ifs >/dev/null && ./configure -q && make -s)
rm -rf "$out/pjdfstest" && mkdir -p "$out/pjdfstest"
cp "$src/pjdfstest/pjdfstest" "$out/pjdfstest/"
cp -R "$src/pjdfstest/tests" "$out/pjdfstest/"

fetch "$src/xfstests" https://github.com/kdave/xfstests "$XFSTESTS"
make -s -C "$src/xfstests" -j"$(nproc)" >/dev/null
cp "$src/xfstests/ltp/fsx" "$src/xfstests/ltp/fsstress" "$out/bin/"

printf 'pjdfstest %s\nxfstests %s\n' "$PJDFSTEST" "$XFSTESTS" >"$out/VERSIONS"
ls -l "$out/bin" "$out/pjdfstest"
