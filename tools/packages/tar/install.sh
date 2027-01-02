#!/bin/sh
# Installs what is in this folder: ./install.sh [--prefix=/usr/local] [--remove]
set -eu
prefix=/usr/local
remove=
for a in "$@"; do
    case $a in
    --prefix=/*) prefix=${a#--prefix=} ;;
    --remove) remove=1 ;;
    *) echo "usage: ./install.sh [--prefix=/full/path] [--remove]" >&2; exit 2 ;;
    esac
done
cd "$(dirname "$0")"
if [ -n "$remove" ]; then
    # Only files that are in this folder as well, and then the folders that are empty.
    find bin libexec share ! -type d | while read -r f; do rm -f "$prefix/$f"; done
    find bin libexec share -depth -mindepth 1 -type d | while read -r d; do rmdir "$prefix/$d" 2>/dev/null || true; done
    echo "removed from $prefix"
    exit 0
fi
find bin libexec share -type d | while read -r d; do mkdir -p "$prefix/$d"; done
# A new file under a new name and then a rename, so a running program keeps the old one.
find bin libexec share ! -type d | while read -r f; do
    cp -P "$f" "$prefix/$f.new"
    mv -f "$prefix/$f.new" "$prefix/$f"
done
echo "installed into $prefix"
case ":$PATH:" in
*":$prefix/bin:"*) ;;
*) echo "put $prefix/bin on your PATH to start the programs by their names" ;;
esac
"$prefix/bin/pplc" --version
