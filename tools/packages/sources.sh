#!/bin/sh
# Copies what the packages are made of into a folder: of each repository what is committed,
# and nothing else: sh sources.sh folder
set -eu
here=$(cd "$(dirname "$0")/../../.." && pwd)
mkdir -p "$1"
to=$(cd "$1" && pwd)
for name in phyre-lang pide ocak ocak-conf mdview phyre-wolf; do
    if [ -n "$(git -C "$here/$name" status --porcelain)" ]; then
        echo "sources.sh: $name has changes that are not committed; they are left out" >&2
    fi
    mkdir -p "$to/$name"
    git -C "$here/$name" archive HEAD | tar x -C "$to/$name"
done
