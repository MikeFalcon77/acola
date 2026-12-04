#!/bin/bash
# baseline.sh CORPUS DIR [NAME...]: on a build host, the corpus's cold builds from a copy on the
# host's disk (design.md D27's lower bound). Clones each project into DIR at its pinned commit,
# warms its dependency caches once, then cleans the tree and times the build. Dependency caches
# live in DIR/cache. Prints "name seconds exit" per project; logs go to DIR/logs.
set -u
corpus=$(realpath "$1") dir=$2
shift 2
mkdir -p "$dir/logs" "$dir/cache"
dir=$(realpath "$dir")
c=$dir/cache
export CARGO_HOME=$c/cargo GOPATH=$c/go GOCACHE=$c/go-build GOTOOLCHAIN=auto
export MAVEN_ARGS="-B -Dmaven.repo.local=$c/m2" GRADLE_USER_HOME=$c/gradle
export npm_config_cache=$c/npm NUGET_PACKAGES=$c/nuget DOTNET_CLI_HOME=$c/dotnet
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1
export jobs
jobs=$(nproc)

# The value of `key` in section `name` of the corpus.
field() {
	awk -v s="[$1]" -v k="$2" '
		/^\[/ { in_s = ($0 == s); next }
		in_s && $1 == k { sub(/^[^=]*= *"/, ""); sub(/" *$/, ""); print; exit }
	' "$corpus"
}

names=("$@")
[ ${#names[@]} -gt 0 ] || mapfile -t names < <(sed -n 's/^\[\(.*\)\]$/\1/p' "$corpus")

echo "# $(date -u +%FT%TZ) $(nproc) CPUs, $(free -g | awk '/^Mem/ {print $2}') GiB"
for n in "${names[@]}"; do
	src=$dir/src/$n log=$dir/logs/$n
	commit=$(field "$n" commit)
	if [ ! -d "$src/.git" ]; then
		git clone -q --recurse-submodules "$(field "$n" repo)" "$src" >"$log.clone" 2>&1 &&
			git -C "$src" checkout -q "$commit" &&
			git -C "$src" submodule update -q --init --recursive || {
			echo "$n - clone"
			continue
		}
	fi
	if [ "$(git -C "$src" rev-parse HEAD)" != "$commit" ]; then
		echo "$n - not at $commit"
		continue
	fi
	warm=$(field "$n" warm)
	if [ -n "$warm" ] && [ ! -e "$src.warm" ]; then
		(cd "$src" && eval "$warm") >"$log.warm" 2>&1 || {
			echo "$n - warm"
			continue
		}
		touch "$src.warm"
	fi
	(cd "$src" && eval "$(field "$n" clean)") >"$log.clean" 2>&1 || {
		echo "$n - clean"
		continue
	}
	start=$(date +%s.%N)
	(cd "$src" && eval "$(field "$n" build)") >"$log.build" 2>&1
	rc=$?
	end=$(date +%s.%N)
	awk -v n="$n" -v s="$start" -v e="$end" -v rc="$rc" 'BEGIN { printf "%s %.1f %d\n", n, e - s, rc }'
done
