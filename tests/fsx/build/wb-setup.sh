#!/bin/sh
# The write-back scenario, step 1: the local state before the build.
set -eu
mkdir -p pre/hl pre/dir/sub pre/locks
printf 'old a\n' > pre/a
printf 'victim\n' > pre/victim
printf 'orig content\n' > pre/hl/orig
ln pre/hl/orig pre/hl/l1
ln pre/hl/orig pre/hl/l2
printf 'x\n' > pre/dir/x
printf 'y\n' > pre/dir/sub/y
printf 'lock 0\n' > pre/locks/lock
printf 'm\n' > pre/modes
chmod 644 pre/modes
printf 'old times\n' > pre/oldtime
ln -s a pre/sl-old
