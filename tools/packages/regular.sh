#!/bin/sh
# In a container of the distribution (deb.sh, rpm.sh): every program as that one links it,
# into the folder $1, below /usr. /src has the sources.
set -eu
to=$1
cp -R /src /b
cd /b/phyre-lang
CC=cc sh tools/bootstrap.sh -o /usr/local/bin/pplc
echo "pplc, its plugins and tools"
DESTDIR=$to sh tools/install.sh --prefix=/usr /usr/local/bin/pplc > /tmp/install.log 2>&1 || { tail -20 /tmp/install.log; exit 1; }
# They are for the compiler of the computer that made them.
rm -rf "$to/usr/libexec/pplc/compiled" "$to/usr/libexec/pplc/licenses"
mkdir -p /usr/local/libexec/pplc
cp -R "$to/usr/libexec/pplc/dsl" /usr/local/libexec/pplc/
for name in pide ocak ocak-conf mdview; do
    echo "$name"
    pplc -c "../$name" --release -o "$to/usr/bin/$name" > /tmp/one.log 2>&1 || { cat /tmp/one.log; exit 1; }
done
ln -s ocak "$to/usr/bin/ocakctl"
strip "$to"/usr/bin/* "$to"/usr/libexec/pplc/dsl/* 2>/dev/null || true
mkdir -p "$to/usr/lib/systemd/system" "$to/usr/lib/sysusers.d" "$to/etc/ocak/groups"
cp ../ocak/ocak.service "$to/usr/lib/systemd/system/"
cat > "$to/usr/lib/sysusers.d/ocak.conf" <<END
u ocak - "ocak, the web server" /
g ocak-admin -
END
sh tools/packages/extras.sh "$to/usr"
