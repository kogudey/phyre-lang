#!/bin/sh
# In the container of static.containerfile, after static.sh and portable.sh: the .tar.gz.
# /src has the sources, /static what those two made, and /out gets it.
set -eu
version=$(sed -n 's/^version = //p' /src/phyre-lang/selfhost/project.ini)
name=ppl-$version-linux-$(uname -m)
d=/tmp/$name
cp -R /static "$d"
for program in pplc pide ocak ocakctl ocak-conf mdview; do
    if [ ! -x "$d/bin/$program" ]; then
        echo "tar.sh: bin/$program was not made" >&2
        exit 1
    fi
done
PATH=$d/bin:$PATH sh /src/phyre-lang/tools/packages/extras.sh "$d"
mkdir -p "$d/share/ppl/systemd"
cp /src/ocak/ocak.service "$d/share/ppl/systemd/"
sed -i 's#/usr/bin/ocak#/usr/local/bin/ocak#' "$d/share/ppl/systemd/ocak.service"
mv "$d"/libexec/pplc/licenses/* "$d/share/doc/ppl/"
rmdir "$d/libexec/pplc/licenses"
cp /src/phyre-lang/tools/packages/tar/* "$d/"
sed -i "s/VERSION/$version/" "$d/README.md"
# The same bytes each time, whoever makes it.
tar c --sort=name --owner=0 --group=0 --numeric-owner --mtime='2027-01-01 00:00Z' -C /tmp "$name" | gzip -9n > "/out/$name.tar.gz"
ls -la "/out/$name.tar.gz"
