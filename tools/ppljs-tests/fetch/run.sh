#!/bin/bash
# Tests std.http.client: the same program, built with pplc and with ppljs, asks
# a local server and has to print the same. It needs node and OpenSSL.
#
# Usage: tools/ppljs-tests/fetch/run.sh <pplc> <ppljs>
set -eu

if [[ $# -ne 2 ]]; then
    echo "usage: run.sh <pplc> <ppljs>" >&2
    exit 2
fi
pplc=$(realpath "$1")
ppljs=$(realpath "$2")
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
work=$(mktemp -d)
server=""
trap '[[ -z "$server" ]] || kill "$server"; rm -rf -- "${work:?}"' EXIT

"$pplc" build "$here/main.ppl" -o "$work/native"
"$ppljs" build "$here/main.ppl" -o "$work/main.js"
node "$here/server.mjs" >"$work/address" &
server=$!
while [[ ! -s "$work/address" ]]; do sleep 0.1; done
address=$(<"$work/address")
"$work/native" "$address" >"$work/native.txt"
node "$work/main.js" "$address" >"$work/js.txt"
diff "$work/native.txt" "$work/js.txt"
echo "the same $(wc -l <"$work/js.txt") lines"
