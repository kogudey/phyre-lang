#!/bin/sh
# Builds pplc with a C compiler only: sh tools/bootstrap.sh [-o pplc]
#
# bootstrap/ has the C that pplc made of its own source at the last release. This compiles it
# to a first pplc, which builds selfhost/ as it is now, and that one builds itself. CC names
# the C compiler (gcc or clang, `cc` without it), and JOBS how many run at once.
set -eu
cd "$(dirname "$0")/.."
out=pplc
if [ "${1:-}" = -o ]; then
    out=$2
fi
case $out in
/*) ;;
*) out=$(pwd)/$out ;;
esac
cc=${CC:-cc}
jobs=${JOBS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Clang stops at 256 nested brackets unless told otherwise. Of GCC and Clang alike, -O1 makes
# this first one fast enough and is done soonest.
more=
if $cc --version 2>/dev/null | grep -qi clang; then
    more=-fbracket-depth=100000
fi
echo "1 of 3: the C in bootstrap/, with $cc"
ls bootstrap/*.c | xargs -P "$jobs" -I{} sh -c '
    '"$cc"' -std=gnu11 -pthread -w -O1 '"$more"' -Ibootstrap -c "$1" -o "$2/$(basename "$1" .c).o"' _ {} "$work"
$cc -pthread -o "$work/first" "$work"/*.o -lm

echo "2 of 3: selfhost/, with that"
(cd selfhost && PPL_LIB_DIR="$(pwd)/../lib" "$work/first" -c . --cc "$cc" -j "$jobs" -o "$work/second" >/dev/null)
echo "3 of 3: selfhost/, with itself"
(cd selfhost && "$work/second" -c . --cc "$cc" -j "$jobs" --release -o "$work/pplc" >/dev/null)
mv "$work/pplc" "$out"
"$out" --version
