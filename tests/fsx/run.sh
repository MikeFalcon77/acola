#!/bin/sh
# run.sh ACOLA HOST TOOLS [SUITE...]: the file-system correctness suites of FSX.md through ACOLA
# against HOST, a Linux build host reached over ssh, from a Linux client.
# TOOLS is the absolute path on HOST of the directory build-tools.sh made. SUITEs: pjdfstest, fsx,
# fsstress, writeback (default: all). The agent must already be on HOST (`acola --install`).
# Exits 1 on a regression against the expected results (FSX.md's open issues are expected),
# 2 on a usage error or if the tools do not run on HOST (fsx and fsstress need libaio and liburing
# if they were built with them: libaio1t64 liburing2 on Ubuntu).
# Trees and logs go to FSX_OUT=DIR, or to a temp dir that is removed when every suite passes.
# A suite's trees are removed, and forgotten on HOST, once it passes (fsstress's take gigabytes). FSX_OPS=N sets fsstress's operations per process (default 5000).
# Needs perl locally and on HOST, prove and unshare on HOST.
set -u
usage() {
	echo "usage: run.sh ACOLA HOST TOOLS [pjdfstest|fsx|fsstress|writeback ...]" >&2
	exit 2
}
[ $# -ge 3 ] || usage
case $1 in
*/*) acola=$(cd "$(dirname "$1")" && pwd)/$(basename "$1") ;;
*) acola=$(command -v "$1") || usage ;;
esac
host=$2 tools=$3
shift 3
case $tools in /*) ;; *) usage ;; esac
[ $# -gt 0 ] || set -- pjdfstest fsx fsstress writeback
for s; do case $s in pjdfstest | fsx | fsstress | writeback) ;; *) usage ;; esac; done
here=$(cd "$(dirname "$0")" && pwd)
out=${FSX_OUT:-$(mktemp -d "${TMPDIR:-/tmp}/acola-fsx.XXXXXX")} || exit 2
mkdir -p "$out/log" || exit 2
out=$(cd "$out" && pwd -P)
log=$out/log
ops=${FSX_OPS:-5000}
failed=0
flags= # extra acola flags for build()

ok() { echo "ok   $1"; }
fail() {
	echo "FAIL $1"
	failed=$((failed + 1))
}
# drop SINCE TREE...: removes the trees if no check failed since the count was SINCE.
drop() {
	since=$1
	shift
	[ "$failed" -eq "$since" ] || return 0
	for t; do
		[ ! -f "$out/$t/.acola" ] || (cd "$out/$t" && "$acola" --forget "$host" >/dev/null 2>&1)
		rm -rf "${out:?}/$t"
	done
}
# tree NAME: a new tree, its root marked by .acola, with the build-side scripts in .fsx.
tree() {
	mkdir -p "$out/$1/.fsx/log" && : >"$out/$1/.acola" &&
		cp "$here"/lib/manifest.pl "$here"/build/*.sh "$out/$1/.fsx/"
}
# build TREE NAME SCRIPT [ARG...]: runs .fsx/SCRIPT through acola in TREE; the build's manifest of
# TREE goes to LOG/NAME-build.m, acola's stderr to LOG/NAME.err. Returns acola's exit code.
build() {
	t=$1 n=$2
	shift 2
	# shellcheck disable=SC2016 # expanded by the build's sh
	(cd "$out/$t" && "$acola" ${flags:+"$flags"} --stats "$host" -- sh -c \
		's=$1; shift; sh ".fsx/$s" "$@" >&2 && exec perl .fsx/manifest.pl .' sh "$@" \
		>"$log/$n-build.m" 2>"$log/$n.err")
}
# same NAME TREE: TREE now matches what the build saw (LOG/NAME-build.m).
same() {
	perl "$here/lib/manifest.pl" "$out/$2" >"$log/$1-client.m" &&
		perl "$here/lib/compare.pl" "$log/$1-build.m" "$log/$1-client.m"
}
# session NAME TREE SCRIPT [ARG...]: a build that must exit 0 and leave TREE as the build saw it.
# On a failure TREE's .fsx/log goes to LOG/NAME-tree.
session() {
	n=$1 t=$2 f=$failed
	shift 2
	build "$t" "$n" "$@"
	rc=$?
	if [ "$rc" -ne 0 ]; then
		fail "$n: acola exited $rc"
		tail -5 "$log/$n.err"
	elif same "$n" "$t"; then
		ok "$n: the client's tree is the build's"
	else
		fail "$n: the client's tree differs from the build's"
	fi
	[ "$failed" -eq "$f" ] || cp -R "$out/$t/.fsx/log" "$log/$n-tree"
}

pjdfstest() {
	f0=$failed
	tree pjd
	# The baseline: a plain directory on HOST, in the kind of user namespace acola's build gets.
	ssh -n -o BatchMode=yes "$host" "d=\$(mktemp -d) && cd \"\$d\" &&
		unshare --user --map-root-user --mount prove -rv '$tools/pjdfstest/tests'; cd / && rm -rf \"\$d\"" \
		>"$log/pjd-baseline.log" 2>&1
	(cd "$out/pjd" && "$acola" --stats "$host" -- prove -rv "$tools/pjdfstest/tests") \
		>"$log/pjd-acola.log" 2>"$log/pjd-acola.err"
	rc=$? # prove exits 1: some tests fail in the baseline too
	if [ "$rc" -gt 1 ]; then
		fail "pjdfstest: acola exited $rc"
		tail -5 "$log/pjd-acola.err"
	elif perl "$here/lib/pjd.pl" "$log/pjd-baseline.log" "$log/pjd-acola.log" "$here/pjdfstest-known.txt"; then
		ok "pjdfstest: no regression against the baseline"
	else
		fail "pjdfstest: regressions against the baseline"
	fi
	drop "$f0" pjd
}

fsx() {
	f0=$failed
	tree fsx
	session fsx fsx fsx.sh "$tools"
	drop "$f0" fsx
}

fsstress() {
	for seed in 11 22 33; do
		f0=$failed
		tree "fss$seed"
		session "fsstress-$seed" "fss$seed" fsstress.sh "$tools" "$seed" "$ops"
		[ "$seed" = 11 ] || drop "$f0" "fss$seed"
	done
	# A second session over the first one's tree.
	f0=$failed
	session fsstress-12 fss11 fsstress.sh "$tools" 12 "$ops"
	drop "$f0" fss11
}

writeback() {
	f0=$failed
	if ! { tree wb && mkdir -p "$out/ref" &&
		(cd "$out/wb" && sh .fsx/wb-setup.sh) && (cd "$out/ref" && sh "$here/build/wb-setup.sh"); }; then
		fail "writeback: setup"
		return
	fi
	# The trees are compared mode for mode, and the build makes a setgid file (m2755): keep it as
	# the build leaves it. Dropping set-id bits by default is tested in acola-local.
	flags=--keep-setid
	for step in 1 2; do
		script=wb-build.sh
		[ "$step" = 1 ] || script=wb-build2.sh
		session "writeback-$step" wb "$script"
		# The same steps run locally: outputs must match, all but the times of their making.
		if (cd "$out/ref" && sh "$here/build/$script") >"$log/writeback-$step-ref.out" 2>&1 &&
			perl "$here/lib/manifest.pl" "$out/ref" >"$log/writeback-$step-ref.m" &&
			perl "$here/lib/compare.pl" --no-mtime "$log/writeback-$step-ref.m" "$log/writeback-$step-client.m"; then
			ok "writeback-$step: the client's tree is a local run's"
		else
			fail "writeback-$step: the client's tree differs from a local run's"
		fi
	done
	flags=
	drop "$f0" wb ref
}

echo "acola: $("$acola" --version 2>&1)"
echo "logs: $out"
if ! ssh -n -o BatchMode=yes "$host" "cd '$tools' && ldd bin/fsx bin/fsstress pjdfstest/pjdfstest" >"$log/ldd" 2>&1 ||
	grep -q 'not found' "$log/ldd"; then
	cat "$log/ldd"
	echo "run.sh: the tools in $tools do not run on $host" >&2
	exit 2
fi
for s; do
	case $s in
	pjdfstest) pjdfstest ;;
	fsx) fsx ;;
	fsstress) fsstress ;;
	writeback) writeback ;;
	esac
done
if [ $failed -eq 0 ]; then
	[ -n "${FSX_OUT:-}" ] || rm -rf "$out"
	echo "all passed"
else
	echo "failed; trees and logs in $out"
fi
[ $failed -eq 0 ]
