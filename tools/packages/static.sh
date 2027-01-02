#!/bin/sh
# In the container of static.containerfile: the programs of the .tar.gz, each with all that it
# needs inside. /src has the sources and /out gets bin/ and libexec/. ocak is made by
# portable.sh, since it loads the libraries of the sites while it runs.
set -eu
cp -R /src /b
cd /b/phyre-lang
echo "pplc, from the C in bootstrap/"
sh tools/bootstrap.sh -o /usr/local/bin/pplc

bin=/out/bin
dsl=/out/libexec/pplc/dsl
mkdir -p "$bin" "$dsl" /usr/local/libexec/pplc/dsl
made() { # the program, then what it is made of
    out=$1
    shift
    if ! pplc "$@" --release -static -o "$out" > "/tmp/$(basename "$out").log" 2>&1; then
        cat "/tmp/$(basename "$out").log" >&2
        echo "static.sh: $(basename "$out") could not be made" >&2
        return 1
    fi
    echo "$(basename "$out")"
}
all() { # waits for the jobs given by their numbers
    for job in "$@"; do
        wait "$job"
    done
}

jobs=
made "$bin/pplc" -c selfhost & jobs="$jobs $!"
for name in css html regex shell sql ui; do
    made "$dsl/$name" build "plugins/$name.ppl" & jobs="$jobs $!"
done
all $jobs
cp "$dsl"/* /usr/local/libexec/pplc/dsl/

jobs=
made "$dsl/ui-view" build plugins/ui_view/main.ppl & jobs="$jobs $!"
made "$dsl/html-view" -c plugins/html_view & jobs="$jobs $!"
for name in sqlite mysql pgsql tester; do
    made "$bin/ppl-$name" build "plugins/ppl_$name.ppl" & jobs="$jobs $!"
done
for name in pide ocak-conf mdview; do
    made "$bin/$name" -c "../$name" & jobs="$jobs $!"
done
all $jobs
mkdir -p /out/libexec/pplc/linux
cp /usr/local/libexec/pplc/linux/* /out/libexec/pplc/linux/
mkdir -p /out/libexec/pplc/licenses
cp /usr/local/share/licenses/openssl/LICENSE.txt /out/libexec/pplc/licenses/OpenSSL-LICENSE.txt
strip "$bin"/* "$dsl"/*
for f in "$bin"/* "$dsl"/*; do
    if readelf -l "$f" | grep -q 'program interpreter'; then
        echo "static.sh: $f is not static" >&2
        exit 1
    fi
done
