#!/bin/sh
# Needs pplc, ocak and the headers of SQLite and OpenSSL. Starts the shop with an empty database and walks through it (walk_test.ppl): sh test.sh [port]
set -eu
cd "$(dirname "$0")"
port=${1:-18473}
folder=$(mktemp -d)
sh ../shop/run.sh "$port" "$folder" > "$folder/out" 2>&1 &
server=$!
trap 'kill $server 2>/dev/null || true; wait $server 2>/dev/null || true; rm -rf "$folder"' EXIT
log=$folder/run/logs/shop/error.log
n=0
until grep -q 'the first admin' "$log" 2>/dev/null; do
    n=$((n + 1))
    if [ $n -gt 600 ] || ! kill -0 $server 2>/dev/null; then
        cat "$folder/out" "$log" 2>/dev/null
        exit 1
    fi
    sleep 0.2
done
SHOP_URL=http://127.0.0.1:$port SHOP_PASSWORD=$(sed -n 's/.*with the password //p' "$log") "${PPLC:-pplc}" test .
