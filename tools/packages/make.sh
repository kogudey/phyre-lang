#!/bin/sh
# Makes the packages for Linux and Windows, in containers and from what is committed:
#
#   sh tools/packages/make.sh folder [tar] [deb] [rpm] [windows]      all without a name
#
# It needs podman and a network the first time. The folder gets the packages and SHA256SUMS.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
[ $# -ge 1 ] || { sed -n '2,/^set/{/^set/d;s/^# \{0,1\}//;p;}' "$0"; exit 2; }
mkdir -p "$1"
out=$(cd "$1" && pwd)
shift
what=${*:-tar deb rpm windows}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
sh "$here/sources.sh" "$work/src"
mkdir -p "$work/static/bin"
image() {
    podman build -q -t "ppl-$1" -f "$here/$1.containerfile" "$here/../.." >/dev/null
}
run() { # the image, the recipe, then more options of podman
    i=$1 r=$2
    shift 2
    podman run --rm --security-opt label=disable -v "$work/src:/src:ro" "$@" "localhost/ppl-$i" sh "/src/phyre-lang/tools/packages/$r.sh"
}
one() {
    case $1 in
    tar)
        image static
        image portable
        run static static -v "$work/static:/out"
        run portable portable -v "$work/static:/out" -v "$work/static/bin/pplc:/pplc:ro"
        run static tar -v "$work/static:/static:ro" -v "$out:/out"
        ;;
    deb | rpm | windows)
        image "$1"
        run "$1" "$1" -v "$out:/out"
        ;;
    esac
}
# Side by side, each with a log that shows when it failed.
jobs=
for w in $what; do
    case $w in
    tar | deb | rpm | windows) ;;
    *) echo "make.sh: I do not know \`$w\`" >&2; exit 2 ;;
    esac
    (one "$w" > "$work/$w.log" 2>&1 && echo "$w: made") || { tail -30 "$work/$w.log" >&2; echo "$w: failed" >&2; exit 1; } &
    jobs="$jobs $!"
done
failed=
for job in $jobs; do
    wait "$job" || failed=1
done
[ -z "$failed" ] || exit 1
# The `~` that .deb and .rpm have before "alpha" is not for file names: some places for
# downloads change it, and the checksums would name other files.
for f in "$out"/*~*; do
    [ ! -e "$f" ] || mv "$f" "$(echo "$f" | tr '~' '-')"
done
(cd "$out" && sha256sum ./*.tar.gz ./*.deb ./*.rpm ./*.zip ./*.exe 2>/dev/null | sed 's# \./# #' > SHA256SUMS)
cat "$out/SHA256SUMS"
