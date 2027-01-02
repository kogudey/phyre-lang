#!/bin/sh
# Writes bootstrap/: the C that pplc makes of its own source, for a first build without a
# pplc (tools/bootstrap.sh). For a release, or when selfhost/ uses something that the
# snapshot does not know yet: sh tools/snapshot.sh [pplc]
set -eu
cd "$(dirname "$0")/.."
pplc=$(realpath "${1:-pplc}")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp -R selfhost "$work/selfhost"
# The library is in lib/ already, so the snapshot has no copy of it.
"$pplc" run tools/embed.ppl --empty "$work/selfhost/embed.ppl"
"$pplc" run tools/embed_js.ppl --empty "$work/selfhost/jsgen/embed.ppl"
(cd "$work/selfhost" && "$pplc" -c . --release --emit-c "$work/c" -o "$work/pplc" >/dev/null)
rm -rf bootstrap
mkdir bootstrap
cp "$work"/c/*.[ch] selfhost/cli/host_sys.[ch] bootstrap/
if ls "$work"/c/*.bin >/dev/null 2>&1; then
    echo "snapshot: a text of 64 KB or more is in a file of its own, which not every C compiler takes in" >&2
    exit 1
fi
echo "bootstrap/: $(ls bootstrap | wc -l) files, $(du -sh bootstrap | cut -f1)"
