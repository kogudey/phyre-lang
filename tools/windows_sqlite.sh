#!/bin/sh
# Makes SQLite for programs for Windows (spec 15.4), which `pplc
# --target=windows` finds beside itself:
#
#   sh tools/windows_sqlite.sh [--prefix=/usr/local] [path/to/amalgamation]
#
#   <prefix>/libexec/pplc/windows/{sqlite3.h,libsqlite3.a}
#
# The amalgamation is the folder with sqlite3.c and sqlite3.h. Without it, curl
# gets the release named below from https://sqlite.org/download.html, which needs
# openssl, to check it, and unzip. CC names another compiler than
# x86_64-w64-mingw32-gcc. DESTDIR goes before the prefix.
set -eu

release=2026/sqlite-amalgamation-3550000
sum=d1ae05ff834bde94ce8d795034d3727ea12fae09711b96703539ba580b824214 # SHA3-256
prefix=/usr/local
from=
for a in "$@"; do
    case $a in
        --prefix=/*) prefix=${a#--prefix=} ;;
        -h | --help) sed -n '2,/^set/{/^set/d;s/^# \{0,1\}//;p;}' "$0"; exit 0 ;;
        -*) echo "windows_sqlite.sh: I do not know \`$a\`; a prefix is a full path, as in --prefix=/usr/local" >&2; exit 2 ;;
        *) from=$a ;;
    esac
done
cc=${CC:-x86_64-w64-mingw32-gcc}
ar=${AR:-x86_64-w64-mingw32-ar}
to=${DESTDIR:-}$prefix/libexec/pplc/windows
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
if [ -z "$from" ]; then
    curl -sSfL -o "$work/sqlite.zip" "https://sqlite.org/$release.zip"
    if [ "$(openssl dgst -sha3-256 -r "$work/sqlite.zip" | cut -d' ' -f1)" != "$sum" ]; then
        echo "windows_sqlite.sh: the download of SQLite is not what it should be" >&2
        exit 1
    fi
    unzip -q "$work/sqlite.zip" -d "$work"
    from=$work/$(basename "$release")
fi
if [ ! -f "$from/sqlite3.c" ] || [ ! -f "$from/sqlite3.h" ]; then
    echo "windows_sqlite.sh: $from has no sqlite3.c and sqlite3.h; they are at https://sqlite.org/download.html" >&2
    exit 1
fi
"$cc" -O2 -c "$from/sqlite3.c" -o "$work/sqlite3.o" \
    -DSQLITE_THREADSAFE=1 -DSQLITE_ENABLE_COLUMN_METADATA -DSQLITE_ENABLE_DBSTAT_VTAB \
    -DSQLITE_ENABLE_FTS4 -DSQLITE_ENABLE_FTS5 -DSQLITE_ENABLE_MATH_FUNCTIONS \
    -DSQLITE_ENABLE_RTREE -DSQLITE_ENABLE_UNLOCK_NOTIFY -DSQLITE_USE_URI=1
"$ar" rcs "$work/libsqlite3.a" "$work/sqlite3.o"
mkdir -p "$to"
cp "$from/sqlite3.h" "$to/sqlite3.h"
cp "$work/libsqlite3.a" "$to/libsqlite3.a"
echo "installed $to/libsqlite3.a"
