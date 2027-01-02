#!/bin/sh
# In a container: what is the same in every package, into the folder $1, as below a prefix:
# share/ with desktop entries, icons, the book, the examples and the licenses. /src has the
# sources, and pplc with its plugins is on the PATH.
set -eu
to=$1
mkdir -p "$to/share/applications" "$to/share/icons/hicolor/scalable/apps" "$to/share/doc/ppl" "$to/share/ppl"
cp /src/pide/org.ppl.pide.desktop /src/mdview/org.ppl.mdview.desktop /src/ocak-conf/org.ppl.ocak-conf.desktop "$to/share/applications/"
cp /src/pide/icons/pide.svg "$to/share/icons/hicolor/scalable/apps/org.ppl.pide.svg"
cp /src/mdview/icons/mdview.svg "$to/share/icons/hicolor/scalable/apps/org.ppl.mdview.svg"
cp -R /src/phyre-lang/examples "$to/share/ppl/examples"
cp /src/phyre-lang/LICENSE /src/phyre-lang/RELEASE_NOTES.md /src/phyre-lang/THIRD-PARTY.md /src/phyre-lang/spec/platforms.md "$to/share/doc/ppl/"
cp /src/phyre-lang/lib/std/ui/fonts/OFL.txt "$to/share/doc/ppl/"
rm -rf /tmp/book
cp -R /src/phyre-lang /tmp/book
cd /tmp/book
pplc -c docs/tool -o /tmp/make-book >/dev/null 2>&1
/tmp/make-book --pplc "$(command -v pplc)" docs | tail -1
cp -R docs/html "$to/share/doc/ppl/html"
