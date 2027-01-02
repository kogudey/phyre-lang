#!/bin/sh
# Installs pplc and the DSL plugins that come with it (spec 14.4):
#
#   sudo sh tools/install.sh [--prefix=/usr/local] [path/to/pplc]
#
#   <prefix>/bin/pplc
#   <prefix>/libexec/pplc/dsl/{css,html,regex,shell,sql,ui}
#   <prefix>/libexec/pplc/dsl/ui-view    the UI designer, for editors
#   <prefix>/libexec/pplc/dsl/html-view  the HTML designer, when the browser's sources are there
#   <prefix>/libexec/pplc/compiled       the standard library, compiled
#   <prefix>/libexec/pplc/licenses       the terms of PPL and of its parts by others
#   <prefix>/bin/{ppl-sqlite,ppl-mysql,ppl-pgsql}  check SQL blocks with a database
#   <prefix>/bin/ppl-tester              runs the tests that a change can touch
#
# ppl-sqlite needs sqlite3.h and ppl-mysql and ppl-pgsql the headers of
# OpenSSL; what misses its headers is left out.
#
# The plugins are built with the pplc that is installed, so both always
# belong together: run it again for every new pplc. Without a path it takes
# the pplc in the folder above tools/, or else the one that is installed in
# <prefix> and builds only the plugins. DESTDIR goes before the prefix, for
# making packages.
set -eu

prefix=/usr/local
pplc=
for a in "$@"; do
    case $a in
        --prefix=/*) prefix=${a#--prefix=} ;;
        -h | --help) sed -n '2,/^set/{/^set/d;s/^# \{0,1\}//;p;}' "$0"; exit 0 ;;
        -*) echo "install.sh: I do not know \`$a\`; a prefix is a full path, as in --prefix=/usr/local" >&2; exit 2 ;;
        *) pplc=$a ;;
    esac
done

sources=$(cd "$(dirname "$0")/.." && pwd)
to=${DESTDIR:-}$prefix
if [ -z "$pplc" ]; then
    pplc=$to/bin/pplc
    if [ -f "$sources/pplc" ]; then pplc=$sources/pplc; fi
fi
if [ ! -x "$pplc" ] || [ -d "$pplc" ]; then
    echo "install.sh: there is no pplc at $pplc; give its path" >&2
    exit 1
fi
pplc=$(cd "$(dirname "$pplc")" && pwd)/$(basename "$pplc")

mkdir -p "$to/bin" "$to/libexec/pplc/dsl"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# All are built before the first is put in place.
for name in css html regex shell sql ui; do
    echo "building the plugin $name"
    "$pplc" build "$sources/plugins/$name.ppl" --release -o "$work/$name"
done

echo "building the UI designer, ui-view"
"$pplc" build "$sources/plugins/ui_view/main.ppl" --release -dsl:css "$work/css" -dsl:ui "$work/ui" -o "$work/ui-view"
panels=ui-view

# It draws with the engine of the browser, a library in the project beside this one, or
# where PPL_BROWSER says.
view=$sources/plugins/html_view
browser=$sources/../phyre-wolf
if [ -n "${PPL_BROWSER:-}" ]; then
    browser=$(cd "$PPL_BROWSER" && pwd)
    cp -r "$view" "$work/html_view"
    view=$work/html_view
    sed "s|^engine = .*|engine = $browser/engine|" "$sources/plugins/html_view/project.ini" > "$view/project.ini"
fi
if [ -f "$browser/engine/project.ini" ]; then
    echo "building the HTML designer, html-view"
    "$pplc" -c "$view" --release -dsl:css "$work/css" -dsl:ui "$work/ui" -o "$work/html-view"
    panels="$panels html-view"
else
    echo "html-view, the HTML designer, is left out: the browser's sources are not in $browser" >&2
fi

tools=
for name in sqlite mysql pgsql; do
    echo "building ppl-$name"
    if "$pplc" build "$sources/plugins/ppl_$name.ppl" --release -o "$work/ppl-$name" 2> "$work/why"; then
        tools="$tools ppl-$name"
    elif [ "$name" = sqlite ] && grep -q 'sqlite3\.h' "$work/why"; then
        echo "ppl-sqlite is left out: this system has no sqlite3.h" >&2
    elif [ "$name" != sqlite ] && grep -q 'openssl/.*\.h' "$work/why"; then
        echo "ppl-$name is left out: this system has no headers of OpenSSL" >&2
    else
        cat "$work/why" >&2
        exit 1
    fi
done

echo "building ppl-tester"
"$pplc" build "$sources/plugins/ppl_tester.ppl" --release -o "$work/ppl-tester"
tools="$tools ppl-tester"

# So that the first build of a program does not compile the standard library.
echo "compiling the standard library, which takes about half a minute"
"$pplc" prepare "$work/compiled"

# A new file under a new name and then a rename, so a running program
# keeps the old one.
put() {
    cp "$1" "$2.new"
    chmod 755 "$2.new"
    mv -f "$2.new" "$2"
    echo "installed $2"
}

if ! [ "$pplc" -ef "$to/bin/pplc" ]; then
    put "$pplc" "$to/bin/pplc"
fi
for name in css html regex shell sql ui $panels; do
    put "$work/$name" "$to/libexec/pplc/dsl/$name"
done
for name in $tools; do
    put "$work/$name" "$to/bin/$name"
done
# Only names that pplc gives: two rows of 12 digits and `.o` or `.d`.
mkdir -p "$to/libexec/pplc/compiled"
find "$to/libexec/pplc/compiled" -maxdepth 1 -type f -name '????????????????????????.[od]' -exec rm -f {} +
cp "$work/compiled"/* "$to/libexec/pplc/compiled/"
chmod 644 "$to/libexec/pplc/compiled"/*
echo "installed $to/libexec/pplc/compiled"
mkdir -p "$to/libexec/pplc/licenses"
for name in LICENSE THIRD-PARTY.md; do
    cp "$sources/$name" "$to/libexec/pplc/licenses/$name"
done
cp "$sources/lib/std/ui/fonts/OFL.txt" "$to/libexec/pplc/licenses/OFL.txt"
chmod 644 "$to/libexec/pplc/licenses"/*
echo "installed $to/libexec/pplc/licenses"
"$to/bin/pplc" --version
