#!/bin/sh
# In the container of windows.containerfile: the installer for Windows and the same files as
# a .zip. /src has the sources and /out gets both.
set -eu
cp -R /src /b
cd /b/phyre-lang
version=$(sed -n 's/^version = //p' selfhost/project.ini)
name=ppl-$version-windows-x86_64
to=/tmp/$name
dsl=$to/libexec/pplc/dsl
mkdir -p "$to/bin" "$dsl" /usr/local/libexec/pplc/dsl
echo "pplc, from the C in bootstrap/"
sh tools/bootstrap.sh -o /usr/local/bin/pplc

made() { # the program, then what it is made of
    out=$1
    shift
    if ! pplc "$@" --release -o "$out" > "/tmp/$(echo "$out" | tr / _).log" 2>&1; then
        cat "/tmp/$(echo "$out" | tr / _).log" >&2
        echo "windows.sh: $(basename "$out") could not be made" >&2
        return 1
    fi
    echo "$out"
}
all() { # waits for the jobs given by their numbers
    for job in "$@"; do
        wait "$job"
    done
}

# The plugins for this computer make the blocks in the programs, and the examples of the book.
jobs=
for plugin in css html regex shell sql ui; do
    made "/usr/local/libexec/pplc/dsl/$plugin" build "plugins/$plugin.ppl" & jobs="$jobs $!"
done
all $jobs
jobs=
for plugin in css html regex shell sql ui; do
    made "$dsl/$plugin" build "plugins/$plugin.ppl" --target=windows & jobs="$jobs $!"
done
made "$to/bin/pplc" -c selfhost --target=windows & jobs="$jobs $!"
all $jobs
jobs=
made "$dsl/ui-view" build plugins/ui_view/main.ppl --target=windows & jobs="$jobs $!"
made "$dsl/html-view" -c plugins/html_view --target=windows & jobs="$jobs $!"
for tool in sqlite mysql pgsql tester; do
    made "$to/bin/ppl-$tool" build "plugins/ppl_$tool.ppl" --target=windows & jobs="$jobs $!"
done
for program in pide mdview; do
    made "$to/bin/$program" -c "../$program" --target=windows & jobs="$jobs $!"
done
all $jobs
x86_64-w64-mingw32-strip "$to"/bin/*.exe "$dsl"/*.exe

mkdir -p "$to/libexec/pplc/windows" "$to/share/icons"
cp /usr/local/libexec/pplc/windows/* "$to/libexec/pplc/windows/"
sh tools/packages/extras.sh "$to"
# Desktop entries and drawn icons are for Linux.
rm -rf "$to/share/applications" "$to/share/icons"
mkdir "$to/share/icons"
cp ../pide/icons/pide.ico ../mdview/icons/mdview.ico "$to/share/icons/"
cp /usr/local/libexec/pplc/windows/SDL3-LICENSE.txt "$to/share/doc/ppl/"
sed "s/VERSION/$version/g" tools/packages/windows/README.txt | sed 's/$/\r/' > "$to/README.txt"

# The installer has the files as constants of its program.
work=/tmp/setup
mkdir "$work"
cp tools/setup/*.ppl tools/setup/project.ini "$work/"
files=$(cd "$to" && find . -type f | sed 's#^\./##' | LC_ALL=C sort)
{
    echo '// Written by tools/packages/windows.sh.'
    sed -n '/^public record piece {/,/^}/p' tools/setup/payload.ppl
    echo
    echo "public const string VERSION = \"$version\";"
    n=0
    echo "$files" | while read -r f; do
        n=$((n + 1))
        gzip -9nc "$to/$f" > "$work/$n.gz"
        echo "@embed(\"/$n.gz\")"
        echo "const bytes PIECE_$n;"
    done
    echo
    echo 'public fn pieces(): array<piece> {'
    echo '    return ['
    n=0
    echo "$files" | while read -r f; do
        n=$((n + 1))
        echo "        piece(path: \"$f\", data: PIECE_$n),"
    done
    echo '    ];'
    echo '}'
} > "$work/payload.ppl"
made "/tmp/ppl-setup" -c "$work" --target=windows
x86_64-w64-mingw32-strip /tmp/ppl-setup.exe
cp /tmp/ppl-setup.exe "/out/$name-setup.exe"
# The same bytes each time, whoever makes it.
find "$to" -exec touch -d '2027-01-01 00:00Z' {} +
rm -f "/out/$name.zip"
(cd /tmp && find "$name" -type f | LC_ALL=C sort | TZ=UTC zip -9Xq "/out/$name.zip" -@)
ls -la "/out/$name.zip" "/out/$name-setup.exe"
