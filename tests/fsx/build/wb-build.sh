#!/bin/sh
# The write-back scenario, step 2: the first build.
set -eu
export TZ=UTC
# 1. a binary (1.2 MB, 0755) and 20 hard links, some in another directory
mkdir -p bin bin/more
yes 'acola binary 0123456789 abcdefghijklmnopqrstuvwxyz' | head -c 1200000 > bin/tool
printf '\177ELF tail\n' >> bin/tool
chmod 755 bin/tool
i=1
while [ $i -le 20 ]; do
  if [ $i -le 10 ]; then ln bin/tool bin/link$i; else ln bin/tool bin/more/link$i; fi
  i=$((i+1))
done
printf 'small bin\n' > bin/small; chmod 755 bin/small
# 2. rename over an existing name: pre-existing target, new target, and write-then-rename
printf 'new a\n' > pre/a.tmp && mv pre/a.tmp pre/a
printf 'replacement\n' > pre/repl && mv pre/repl pre/victim
printf 'first\n' > n1; printf 'second\n' > n2; mv n2 n1
printf 'tmp\n' > out.tmp; mv out.tmp out
# 3. delete and recreate one name 10 times, pre-existing and new
i=1
while [ $i -le 10 ]; do
  rm -f pre/locks/lock; printf 'lock %d\n' $i > pre/locks/lock
  rm -f newlock; printf 'newlock %d\n' $i > newlock
  i=$((i+1))
done
# 4. rewrite a hard-linked file: pre-existing in place, new in place, new via append
printf 'rewritten\n' > pre/hl/orig
mkdir -p hl2
printf 'hl2 orig\n' > hl2/a; ln hl2/a hl2/b; ln hl2/a hl2/c
printf 'hl2 rewritten\n' > hl2/a
printf 'appended\n' >> hl2/c
# 5. chmod
chmod 600 pre/modes
printf 'p\n' > m600; chmod 600 m600
printf 'p\n' > m750; chmod 750 m750
printf 'p\n' > m444; chmod 444 m444
printf 'p\n' > m2755; chmod 2755 m2755 || true
mkdir d700; chmod 700 d700
# 6. mtimes earlier than the birth time (new and pre-existing), and a future one
printf 't\n' > t2000; touch -t 200001020304.05 t2000
printf 't\n' > t1975; touch -t 197501010000 t1975
touch -t 200306070809.10 pre/oldtime
printf 't\n' > tfuture; touch -t 203012312359 tfuture
printf 't\n' > tlinked; ln tlinked tlinked2; touch -t 201001010000 tlinked
# 7. symlinks
ln -s n1 sl-rel
ln -s /etc/hosts sl-abs
ln -s does-not-exist sl-dangling
ln -s bin sl-dir
ln -s ../out hl2/sl-up
rm pre/sl-old; ln -s victim pre/sl-old
ln -s a sl-replaced; rm sl-replaced; ln -s b sl-replaced
# 8. empty directories
mkdir empty
mkdir -p deep/empty/inner
# 9. rename a directory with contents: new and pre-existing
mkdir -p d1/sub; printf '1\n' > d1/f; printf '2\n' > d1/sub/g; ln -s f d1/sl
mv d1 d2
mv pre/dir pre/dir-renamed
mkdir -p r1/a/b; printf 'deep\n' > r1/a/b/c; mv r1/a r1/a2; mv r1 r2
# 10. a removed directory and a removed file
mkdir gone; printf 'x\n' > gone/x; rm -r gone
printf 'x\n' > gonefile; rm gonefile
