#!/bin/bash
# Makes pide for a browser: one page with all of its script in it, and with the
# compiler as a program that pide starts there.
#
# Usage: pide_web/build.sh <pplc> [<page>]
#   <pplc>  the compiler, built from selfhost/ of this folder; under the name
#           ppljs, through a link that this makes, it writes JavaScript
#   <page>  where the page goes, pide.html by default
set -euo pipefail

if [[ $# -lt 1 || $# -gt 2 ]]; then
    echo "usage: pide_web/build.sh <pplc> [<page>]" >&2
    exit 2
fi
pplc=$(realpath "$1")
page=$(realpath -m "${2:-pide.html}")
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf -- "${work:?}"' EXIT

ln -s "$pplc" "$work/ppljs"
"$pplc" build "$root/plugins/css.ppl" -o "$work/css"
"$pplc" build "$root/plugins/ui.ppl" -o "$work/ui"

# The compiler: selfhost with another start, with what stands for the system
# in a page, and with the plugins in it, which are no programs there.
cp -r "$root/selfhost" "$work/compiler"
cp "$root/pide_web/compiler/main.ppl" "$work/compiler/main.ppl"
cp "$root/pide_web/compiler/host.ppl" "$work/compiler/cli/host.ppl"
command rm -- "$work"/compiler/cli/host_sys.*
cp "$root/plugins/protocol.ppl" "$work/compiler/"
for name in regex css ui; do
    sed '/^try serve(new .*);$/d' "$root/plugins/$name.ppl" > "$work/compiler/$name.ppl"
done

# pide's own files but its start and its tests, and those of this folder.
mkdir "$work/pide"
cp "$root"/../pide/*.ppl "$work/pide/"
cp -r "$root/../pide/icons" "$work/pide/icons"
cp -r "$root/../pide/po" "$work/pide/po"
# The texts of this folder are translated in its own po, without their headers here.
for l in "$root"/pide_web/po/*.po; do
    { echo; sed '1,/^$/d' "$l"; } >> "$work/pide/po/$(basename "$l")"
done
command rm -- "$work"/pide/*_test.ppl
cp "$root"/pide_web/*.ppl "$root"/pide_web/*.txt "$root/pide_web/project.ini" "$work/pide/"

"$work/ppljs" -c "$work/compiler" -o "$work/pplc.js"
# The panel of the plugin ui, which pide shows beside a <:ui block.
"$work/ppljs" -c "$root/plugins/ui_view" "-dsl:css" "$work/css" "-dsl:ui" "$work/ui" -o "$work/ui-view.js"
"$work/ppljs" -c "$work/pide" "-dsl:css" "$work/css" "-dsl:ui" "$work/ui" --program pplc "$work/pplc.js" --program ui-view "$work/ui-view.js" --page "$page"
echo "wrote $page"
