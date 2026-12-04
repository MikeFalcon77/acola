#!/bin/sh
# smoke.sh RBUILD HOST: rbuild's smoke suite (native-protocol design D27).
# Runs the smoke workspace and the prototype's 14 checks through RBUILD
# (sshfs/rbuild or native rbuild) against HOST. Works on copies in a temp dir.
# HOST needs cargo; gcc, make and go for the prototype's checks; mvn optional.
set -u
[ $# -eq 2 ] || {
	echo "usage: smoke.sh RBUILD HOST" >&2
	exit 2
}
case $1 in
*/*) rb=$(cd "$(dirname "$1")" && pwd)/$(basename "$1") ;;
*) rb=$(command -v "$1") || exit 2 ;;
esac
host=$2
here=$(cd "$(dirname "$0")" && pwd)
top=$(cd "$here/../.." && pwd)
tmp=$(mktemp -d "${TMPDIR:-/tmp}/rbuild-smoke.XXXXXX") || exit 1
tmp=$(cd "$tmp" && pwd -P)
t0=$(date +%s)
fails=0
skips=0

# The prototype is a shell script; native rbuild is not.
proto=false
if [ "$(head -c 2 "$rb")" = '#!' ] && grep -q sftp-server "$rb"; then proto=true; fi

ok() { echo "ok   $1"; }
fail() {
	echo "FAIL $1${2:+ ($2)}"
	fails=$((fails + 1))
}
check() { # check NAME CONDITION...
	name=$1
	shift
	if "$@"; then ok "$name"; else fail "$name"; fi
}
skip() { # skip NAME REASON
	echo "skip $1 (prototype: $2)"
	skips=$((skips + 1))
}
run() { (cd "$tmp/$1" && shift && timeout -9 120 "$rb" "$@"); }
remote() { ssh -o BatchMode=yes "$host" "$@"; }
elf() { file "$1" 2>/dev/null | grep -q 'ELF 64-bit'; }

cleanup() {
	trap - EXIT INT TERM
	[ -z "${bg-}" ] || kill "$bg" 2>/dev/null
	# Remote scratch dirs: the prototype keeps them in ~/.rbuild/work/<id>.
	if $proto; then
		ids=
		for d in "$tmp"/*/; do ids="$ids $(cd "$d" && "$rb" --id)"; done
		remote "cd ~/.rbuild/work && rm -rf$ids" 2>/dev/null
	fi
	rm -rf "$tmp"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

"$rb" --install "$host" || exit 1
cp -R "$here/smoke" "$tmp/smoke"
for d in hello-c hello-go hello-rust hello-java scratch-c; do
	cp -R "$top/sshfs/examples/$d" "$tmp/$d"
done
ws=$tmp/smoke
want='hello from build.rs from derive(Smoke)'
# Build, copy the binary into the tree, run it from there.
build='cargo build && mkdir -p dist && cp target/debug/smoke dist/ && ./dist/smoke'

# --- Smoke workspace -------------------------------------------------------

workspace_checks() {
s=$(date +%s)
run smoke "$host" sh -c "$build" >"$tmp/cold.log" 2>&1
rc=$?
s=$(($(date +%s) - s))
if [ "$rc" -eq 0 ] && [ "$s" -lt 60 ]; then ok "cold build (${s}s)"; else
	fail "cold build" "exit $rc, ${s}s"
	sed 's/^/     /' "$tmp/cold.log" | tail -20
fi

out=$(tail -1 "$tmp/cold.log")
if elf "$ws/dist/smoke" && [ "$out" = "$want" ]; then ok "artifacts in the local tree"; else
	fail "artifacts in the local tree" "output: $out"
fi
check "target/ stays remote" test -z "$(ls -A "$ws/target")"

sleep 1 # mtimes: the edit must be newer than the last build
sed 's/"{} {}"/"{} {}!"/' "$ws/app/src/main.rs" >"$tmp/main.rs" && cp "$tmp/main.rs" "$ws/app/src/main.rs"
run smoke "$host" sh -c "$build" >"$tmp/incr.log" 2>&1
compiled=$(sed -n 's/^ *Compiling \([^ ]*\) .*/\1/p' "$tmp/incr.log" | tr '\n' ' ')
out=$(tail -1 "$tmp/incr.log")
if [ "$compiled" = "smoke-app " ] && [ "$out" = "$want!" ]; then
	ok "incremental build rebuilds only the edited crate"
else fail "incremental build rebuilds only the edited crate" "compiled: $compiled; output: $out"; fi

if $proto; then
	skip "separate stdout and stderr" "the build's stdout goes to stderr, stdout carries SFTP"
else
	run smoke "$host" sh -c 'echo OUT; echo ERR >&2' >"$tmp/o" 2>"$tmp/e"
	check "separate stdout and stderr" sh -c "[ \"\$(cat '$tmp/o')\" = OUT ] && [ \"\$(cat '$tmp/e')\" = ERR ]"
fi

run smoke "$host" cargo build --bin no-such-bin >/dev/null 2>&1
rc=$?
check "a failing build's exit code (cargo: 101, got $rc)" test "$rc" -eq 101

echo gone >"$ws/victim.txt"
run smoke "$host" test -f victim.txt
rc=$?
rm "$ws/victim.txt"
run smoke "$host" test ! -e victim.txt
check "a file deleted locally is gone on the host" test "$rc$?" = 00

# Ctrl-C: SIGINT to the client's process group. A watcher on the host waits
# for the build, then times from our "go" line until the build has gone.
mkfifo "$tmp/go"
remote 'i=0; until pgrep -fx "sleep 47" >/dev/null; do
		i=$((i + 1)); [ $i -lt 300 ] || exit 1; sleep 0.1; done
	echo ready; read x; t=$(date +%s%N)
	while pgrep -fx "sleep 47" >/dev/null; do sleep 0.02; done
	echo $((($(date +%s%N) - t) / 1000000))' <"$tmp/go" >"$tmp/ms" &
watcher=$!
exec 4>"$tmp/go"
set -m
(cd "$ws" && exec "$rb" "$host" sleep 47) >/dev/null 2>&1 &
pid=$!
set +m
i=0
until grep -q ready "$tmp/ms" || [ $i -ge 300 ]; do
	sleep 0.1
	i=$((i + 1))
done
id=
! $proto || id=$(cd "$ws" && "$rb" --id)
kill -INT -"$pid"
echo go >&4
exec 4>&-
wait "$pid"
wait "$watcher"
ms=$(tail -1 "$tmp/ms")
case $ms in '' | *[!0-9]*) ms=99999 ;; esac
check "Ctrl-C ends the remote build within 2 s (${ms} ms)" test "$ms" -le 2000
# One of the prototype's 14: nothing of the build is left 2 s after Ctrl-C.
left=$(remote "sleep 2; pgrep -f '[s]leep 47${id:+|[r]build-agent $id}' | wc -l" | tr -d ' ')
check "Ctrl-C stops the remote build" test "$left" -eq 0
}

# --- The prototype's 14 checks (sshfs/tests/smoke.sh) on copies ------------

prototype_checks() {
run hello-c "$host" make >/dev/null 2>&1
check "C build writes back to the local tree" test -x "$tmp/hello-c/hello"

run hello-c "$host" sh -c 'exit 7' 2>/dev/null
check "exit code propagates" test $? -eq 7

out=$(run hello-c "$host" sh -c 'seq 200000; echo END' 2>&1 | tail -1)
check "build stdout does not corrupt SFTP" test "$out" = END

# No mount or directory outside the build shows the tree.
marker=rbuild-smoke-marker-$$
: >"$tmp/hello-c/$marker"
run hello-c "$host" sleep 5.1 2>/dev/null &
seen=$(remote 'i=0; until pgrep -fx "sleep 5.1" >/dev/null; do
		i=$((i + 1)); [ $i -lt 300 ] || exit 1; sleep 0.1; done
	{ awk "/ - fuse/ { print \$5 }" /proc/self/mountinfo |
		while read -r m; do [ ! -e "$m/'"$marker"'" ] || echo "$m"; done
	  find ~/.rbuild -maxdepth 5 -name '"$marker"' 2>/dev/null; } | wc -l')
wait
rm "$tmp/hello-c/$marker"
check "mount invisible outside the namespace" test "$(echo "$seen" | tr -d " ")" = 0

run hello-c -R "$host" touch x 2>/dev/null
check "-R makes the tree read-only" test ! -e "$tmp/hello-c/x"

run scratch-c "$host" sh -c 'make && make' >"$tmp/scratch.log" 2>&1
check "scratch build and incremental rebuild" grep -q "is up to date" "$tmp/scratch.log"
check "scratch objects stay remote" test -z "$(ls -A "$tmp/scratch-c/obj")"

run hello-go "$host" go build -o bin/hello . 2>/dev/null
check "Go build" elf "$tmp/hello-go/bin/hello"

has() { remote "[ ! -r ~/.rbuild/env ] || . ~/.rbuild/env; command -v $1" >/dev/null 2>&1; }

for lang in rust:cargo java:mvn; do
	dir=hello-${lang%%:*}
	if has "${lang#*:}"; then
		run "$dir" "$host" ./build.sh >/dev/null 2>&1
		check "${lang%%:*} build, output in dist/" test -n "$(ls -A "$tmp/$dir/dist" 2>/dev/null)"
		check "${lang%%:*} target/ stays remote" test -z "$(ls -A "$tmp/$dir/target" 2>/dev/null)"
	else
		echo "skip ${lang%%:*} build: no ${lang#*:} on $host"
		echo "skip ${lang%%:*} target/: no ${lang#*:} on $host"
	fi
done

# Connection drop: only the local ssh dies.
set -m
(cd "$tmp/hello-c" && exec "$rb" "$host" sleep 31) 2>/dev/null &
pid=$!
set +m
sleep 3
id=
! $proto || id=$(cd "$tmp/hello-c" && "$rb" --id)
kill -KILL $(pgrep -P "$pid" ssh) 2>/dev/null
wait "$pid"
left=$(remote "sleep 2; pgrep -f '[s]leep 31${id:+|[r]build-agent $id}' | wc -l" | tr -d ' ')
check "a dropped connection stops the remote build" test "$left" -eq 0
}

# The two groups use different trees: run them side by side.
prototype_checks >"$tmp/proto.out" 2>&1 &
bg=$!
workspace_checks
wait "$bg"
bg=
cat "$tmp/proto.out"
fails=$((fails + $(grep -c '^FAIL' "$tmp/proto.out")))
skips=$((skips + $(grep -c '^skip' "$tmp/proto.out")))

if ! $proto; then # clear the remote scratch dirs
	for d in smoke scratch-c hello-rust hello-java; do
		run "$d" "$host" sh -c 'for p in target obj; do [ ! -d $p ] || find $p -mindepth 1 -delete; done' 2>/dev/null
	done
fi

echo "$fails failed, $skips skipped, $(($(date +%s) - t0))s"
[ "$fails" -eq 0 ]
