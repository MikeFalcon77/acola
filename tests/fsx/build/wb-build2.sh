#!/bin/sh
# The write-back scenario, step 3: a second build on the tree step 2 left.
set -eu
export TZ=UTC
# unchanged 1.2 MB rewrite of a 21-link file (hashed path: kept with its inode)
yes 'acola binary 0123456789 abcdefghijklmnopqrstuvwxyz' | head -c 1200000 > bin/tool
printf '\177ELF tail\n' >> bin/tool
rm bin/link5
mv bin/more bin/more2
# attributes of a pre-existing hard-linked file: both names share them
touch -t 199901010000 tlinked
chmod 700 tlinked2
# a new hard link to a pre-existing file, and to a pre-existing 21-link file
ln n1 n1-link
ln bin/link1 bin/link-new
# append to a pre-existing hard-linked file
printf 'more\n' >> hl2/b
# rename a hard link onto its sibling (same inode: a no-op)
perl -e 'rename "hl2/a", "hl2/c" or die "rename: $!\n"'
# type changes
rm -r deep; printf 'now a file\n' > deep
rm out; mkdir out; printf 'in out\n' > out/inside
rm sl-rel; printf 'was a link\n' > sl-rel
rm m600; ln -s m750 m600
rmdir empty
rm -r d2
# a pre-existing file renamed across directories, then its old dir removed
mkdir newhome; mv r2/a2/b/c newhome/c; rm -r r2
# truncate a pre-existing file to zero, and extend one with a hole
: > n1
dd if=/dev/zero of=pre/victim bs=1 count=1 seek=3000000 conv=notrunc 2>/dev/null
