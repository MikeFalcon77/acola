#!/bin/sh
# fsstress.sh TOOLS SEED OPS: xfstests fsstress in ./st, 8 processes of OPS operations each, log
# in .fsx/log. Operations the file system lacks fail inside fsstress, as it expects.
mkdir -p st
"$1/bin/fsstress" -d st -s "$2" -n "$3" -p 8 -l 1 >".fsx/log/fsstress-$2.log" 2>&1
