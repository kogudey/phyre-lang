#!/bin/bash
# Tests std.ui in a page: builds examples with ppljs, runs them in jsdom, and
# does what a user does with the mouse and the keys.
#
# Usage: tools/ppljs-tests/page/run.sh <pplc> <ppljs>
#
# Once before that: `npm install` in this folder. jsdom is no browser: it has
# no layout and no painting, so how a page looks is not tested here.
set -eu

if [[ $# -ne 2 ]]; then
    echo "usage: run.sh <pplc> <ppljs>" >&2
    exit 2
fi
pplc=$(realpath "$1")
ppljs=$(realpath "$2")
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf -- "${work:?}"' EXIT

"$pplc" build "$root/plugins/css.ppl" -o "$work/css"
"$pplc" build "$root/plugins/ui.ppl" -o "$work/ui"
for name in ui ui_themes ui_edit ui_editor ui_fetch; do
    "$ppljs" -c "$root/examples/$name" "-dsl:css" "$work/css" "-dsl:ui" "$work/ui" -o "$work/$name.js"
done
"$ppljs" -c "$here/gallery" -o "$work/gallery.js"
"$ppljs" -c "$here/fetch" -o "$work/fetch.js"
"$ppljs" -c "$here/loading" -o "$work/loading.js"
"$ppljs" -c "$here/fill" -o "$work/fill.js"
"$root/pide_web/build.sh" "$pplc" "$work/pide.html"

failed=0
for test in todo controls gallery edit fetch loading fill ui_fetch pide pide_run pide_view; do
    echo "== $test"
    node "$here/$test.mjs" "$work" || failed=1
done
exit "$failed"
