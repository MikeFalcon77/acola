#!/bin/sh
# Print the workspace version from Cargo.toml; with TAG, fail unless TAG is v<version>. Fails
# unless every internal dependency in [workspace.dependencies] asks for exactly that version.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
[ -n "$version" ] || { echo "version.sh: no version in Cargo.toml [workspace.package]" >&2; exit 1; }
stale=$(sed -n '/^\[workspace.dependencies\]/,/^\[/{/path = "crates\//p;}' Cargo.toml | grep -vF "version = \"=$version\"" || true)
[ -z "$stale" ] || { printf 'version.sh: not at =%s in [workspace.dependencies]:\n%s\n' "$version" "$stale" >&2; exit 1; }
if [ $# -eq 0 ]; then echo "$version"; exit 0; fi
[ "$1" = "v$version" ] || { echo "tag $1 does not match the workspace version $version" >&2; exit 1; }
echo "tag $1 matches the workspace version"
