#!/bin/bash
# Tests std.ui.fetch: the same program with a window, built with pplc and with
# ppljs, asks a local server and has to write the same. It needs node, OpenSSL,
# SDL3, and the packages of ../page (`npm install` there).
#
# Usage: tools/ppljs-tests/fetch/window.sh <pplc> <ppljs>
set -eu

if [[ $# -ne 2 ]]; then
    echo "usage: window.sh <pplc> <ppljs>" >&2
    exit 2
fi
pplc=$(realpath "$1")
ppljs=$(realpath "$2")
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
work=$(mktemp -d)
server=""
trap '[[ -z "$server" ]] || kill "$server"; rm -rf -- "${work:?}"' EXIT

"$pplc" -c "$here/window" -o "$work/native"
"$ppljs" -c "$here/window" -o "$work/window.js"
node "$here/server.mjs" >"$work/address" &
server=$!
while [[ ! -s "$work/address" ]]; do sleep 0.1; done
SDL_VIDEODRIVER="${SDL_VIDEODRIVER:-offscreen}" timeout 60 "$work/native" "$(<"$work/address")" >"$work/native.txt"
timeout 60 node "$here/../page/window.mjs" "$work" >"$work/page.txt"
diff "$work/native.txt" "$work/page.txt"
echo "the same $(wc -l <"$work/page.txt") lines"
