# acola's namespace script (design.md D23, Linux), run by the agent as
#   unshare --user --map-root-user --mount --propagation private --pid --fork --kill-child
#     --mount-proc sh -c SCRIPT acola-ns AGENT WORK CWD CMD...
# Inside: PID 1 and uid 0, mapped to the ssh user outside. Only CMD's private mount namespace
# sees the tree. fd 3 hands the FUSE descriptor back to the agent.
set -eu
agent=$1 work=$2 cwd=$3
shift 3
base=${work%/work/*}
src=$work/src
run=$work/run
mount -t tmpfs acola-run "$run"
# Tools that read the home dir from passwd (Java's user.home) must get ours, not /root.
awk -F: -v OFS=: -v h="$HOME" '$3 == 0 { $6 = h } 1' /etc/passwd >"$run/passwd"
mount --bind "$run/passwd" /etc/passwd

"$agent" agent --mount "$src"
exec 3>&-

# .acola-scratch: one relative path per line, kept on this host's disk.
if [ -f "$src/.acola-scratch" ]; then
	while IFS= read -r p || [ -n "$p" ]; do
		case $p in '' | '#'*) continue ;; /* | *..*)
			echo "acola-agent: skipping scratch path $p" >&2
			continue
			;;
		esac
		p=${p%/}
		mkdir -p "$work/scratch/$p"
		[ -d "$src/$p" ] || mkdir -p "$src/$p"
		mount --bind "$work/scratch/$p" "$src/$p"
	done <"$src/.acola-scratch"
fi

# Optional toolchain setup on this host (PATH, JAVA_HOME, CARGO_HOME…).
# shellcheck disable=SC1091
[ ! -f "$base/env" ] || . "$base/env"

cd "$src/$cwd"
rc=0
"$agent" agent --exec "$@" </dev/null || rc=$?
exit "$rc"
