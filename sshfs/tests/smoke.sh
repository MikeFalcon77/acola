#!/bin/sh
# smoke.sh HOST: run acola's checks against HOST (needs gcc, make, go there).
set -u
host=${1:?usage: smoke.sh HOST}
top=$(cd "$(dirname "$0")/.." && pwd)
rb=$top/acola
ex=$top/examples
fails=0

check() { # check NAME CONDITION...
	name=$1
	shift
	if "$@"; then echo "ok   $name"; else
		echo "FAIL $name"
		fails=$((fails + 1))
	fi
}
# timeout's KILL option: -s KILL (GNU, uutils) or -9 (some BSD builds). Split on purpose.
# shellcheck disable=SC2086
{ tkill='-s KILL' && timeout $tkill 1 true; } 2>/dev/null || tkill=-9
# shellcheck disable=SC2086
run() { (cd "$ex/$1" && shift && timeout $tkill 120 "$rb" "$@"); }

"$rb" --install "$host" || exit 1
rm -rf "$ex/hello-c/hello" "$ex/output-c/bin" "$ex/output-c/obj" "$ex/hello-go/bin"

run hello-c "$host" make >/dev/null 2>&1
check "C build writes back to the local tree" test -x "$ex/hello-c/hello"

run hello-c "$host" sh -c 'exit 7' 2>/dev/null
check "exit code propagates" test $? -eq 7

out=$(run hello-c "$host" sh -c 'seq 200000; echo END' 2>&1 | tail -1)
check "build stdout does not corrupt SFTP" test "$out" = END

run hello-c "$host" sleep 6 2>/dev/null &
sleep 4
id=$(cd "$ex/hello-c" && "$rb" --id)
seen=$(ssh "$host" "grep -c ' fuse.sshfs ' /proc/self/mountinfo; ls -A ~/.acola/work/$id/src | wc -l")
wait
check "mount invisible outside the namespace" test "$(echo $seen)" = "0 0"

run hello-c -R "$host" touch x 2>/dev/null
check "-R makes the tree read-only" test ! -e "$ex/hello-c/x"

run output-c "$host" sh -c 'make && make' >"$ex/output-c/.log" 2>&1
check "output dirs: build and incremental rebuild" grep -q "is up to date" "$ex/output-c/.log"
check "output dir objects stay remote" test -z "$(ls -A "$ex/output-c/obj")"
rm -f "$ex/output-c/.log"

run hello-go "$host" go build -o bin/hello . 2>/dev/null
check "Go build" sh -c "file '$ex/hello-go/bin/hello' | grep -q 'ELF 64-bit'"

has() { ssh "$host" "[ ! -r ~/.acola/env ] || . ~/.acola/env; command -v $1" >/dev/null 2>&1; }

for lang in rust:cargo java:mvn; do
	dir=hello-${lang%%:*}
	if has "${lang#*:}"; then
		rm -rf "$ex/$dir/dist" "$ex/$dir/target"
		run "$dir" "$host" ./build.sh >/dev/null 2>&1
		check "${lang%%:*} build, output in dist/" test -n "$(ls -A "$ex/$dir/dist" 2>/dev/null)"
		check "${lang%%:*} target/ stays remote" test -z "$(ls -A "$ex/$dir/target" 2>/dev/null)"
	else
		echo "skip ${lang%%:*}: no ${lang#*:} on $host"
	fi
done

remote_left() {
	sleep 2
	ssh "$host" 'pgrep -f "[r]build-agent|[s]leep 3[01]" | wc -l' | tr -d ' '
}

# Ctrl-C: SIGINT to the client's whole process group.
set -m
(cd "$ex/hello-c" && exec "$rb" "$host" sleep 30) 2>/dev/null &
pid=$!
sleep 3
kill -INT -"$pid"
wait "$pid"
check "Ctrl-C stops the remote build" test "$(remote_left)" -eq 0

# Connection drop: only the local ssh dies.
(cd "$ex/hello-c" && exec "$rb" "$host" sleep 31) 2>/dev/null &
pid=$!
sleep 3
kill -KILL "$(pgrep -P "$pid" -f '^ssh ')"
wait "$pid"
set +m
check "a dropped connection stops the remote build" test "$(remote_left)" -eq 0

echo "$fails failed"
[ "$fails" -eq 0 ]
