#!/bin/sh
# Builds the benchmarks and prints their times: see README.md.
#
#   sh bench/run.sh [name]...
set -eu

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
if [ $# -eq 0 ]; then
    for d in "$here"/*/; do set -- "$@" "$(basename "$d")"; done
fi
for name in "$@"; do
    if [ ! -f "$here/$name/$name.ppl" ]; then
        echo "run.sh: there is no benchmark \`$name\`" >&2
        exit 1
    fi
    "${PPLC:-pplc}" build "$here/$name/$name.ppl" --release -o "$work/ppl"
    "${CC:-cc}" -O2 "$here/$name/$name.c" -o "$work/c"
    # Each prints its result, and its best time in microseconds.
    ppl=$("$work/ppl")
    c=$("$work/c")
    if [ "${ppl% *}" != "${c% *}" ]; then
        echo "run.sh: $name gives ${ppl% *} in PPL and ${c% *} in C" >&2
        exit 1
    fi
    echo "$name ${ppl##* } ${c##* }" | awk '{ printf "%-8s PPL %8.1f ms   C %8.1f ms   %.2f times C\n", $1, $2 / 1000, $3 / 1000, $2 / $3 }'
done
