#!/bin/sh
# In the container of deb.containerfile: the packages for Debian 13, Ubuntu 26.04 and newer.
# /src has the sources, and /out gets them.
set -eu
version=$(sed -n 's/^version = //p' /src/phyre-lang/selfhost/project.ini)
version=$(echo "$version" | sed 's/-/~/')-1
arch=$(dpkg --print-architecture)
all=/tmp/all
sh /src/phyre-lang/tools/packages/regular.sh "$all"

# package NAME "what it is" "what it needs beside its libraries" FILE…
package() {
    name=$1 about=$2 needs=$3
    shift 3
    d=/tmp/deb/$name
    mkdir -p "$d/DEBIAN" "$d/usr/share/doc/$name"
    for f in "$@"; do
        mkdir -p "$d/$(dirname "$f")"
        mv "$all/$f" "$d/$f"
    done
    cp /src/phyre-lang/LICENSE "$d/usr/share/doc/$name/copyright"
    mkdir -p /tmp/shlibs/debian
    : > /tmp/shlibs/debian/control
    found=$(cd /tmp/shlibs && find "$d" -type f -perm -100 ! -name '*.sh' -exec sh -c 'readelf -h "$1" >/dev/null 2>&1' _ {} \; -print | xargs -r dpkg-shlibdeps -O 2>/dev/null | sed -n 's/^shlibs:Depends=//p')
    depends=$(printf '%s, %s' "$found" "$needs" | sed 's/^, //; s/, $//')
    cat > "$d/DEBIAN/control" <<END
Package: $name
Version: $version
Architecture: $arch
Maintainer: Mehmet Emin Akyuz
Installed-Size: $(du -sk "$d" | cut -f1)
Depends: $depends
Recommends: $([ "$name" != ppl ] || echo libsqlite3-dev)
Section: devel
Priority: optional
Description: $about
END
    sed -i '/^Recommends: $/d' "$d/DEBIAN/control"
    if [ -d "$d/etc" ]; then
        find "$d/etc" -type f | sed "s#^$d##" > "$d/DEBIAN/conffiles"
    fi
}
package ocak "web server for sites written in PPL" "ppl" usr/bin/ocak usr/bin/ocakctl usr/lib/systemd/system/ocak.service usr/lib/sysusers.d/ocak.conf etc/ocak
cat > /tmp/deb/ocak/DEBIAN/postinst <<'END'
#!/bin/sh
set -e
if [ "$1" = configure ]; then
    if command -v systemd-sysusers >/dev/null; then
        systemd-sysusers ocak.conf
    else
        getent group ocak-admin >/dev/null || groupadd --system ocak-admin
        getent passwd ocak >/dev/null || useradd --system --no-create-home --shell /usr/sbin/nologin ocak
    fi
    if [ -d /run/systemd/system ]; then systemctl daemon-reload; fi
fi
END
chmod 755 /tmp/deb/ocak/DEBIAN/postinst
package pide "IDE for the programming language PPL" "ppl (= $version), libsdl3-0, git" usr/bin/pide usr/libexec/pplc/dsl/ui-view usr/libexec/pplc/dsl/html-view usr/share/applications/org.ppl.pide.desktop usr/share/icons/hicolor/scalable/apps/org.ppl.pide.svg
package ocak-conf "settings of the web server ocak in a window" "libsdl3-0, openssh-client" usr/bin/ocak-conf usr/share/applications/org.ppl.ocak-conf.desktop
package mdview "viewer for Markdown files" "libsdl3-0" usr/bin/mdview usr/share/applications/org.ppl.mdview.desktop usr/share/icons/hicolor/scalable/apps/org.ppl.mdview.svg
package ppl "compiler, library and documents of the programming language PPL" "gcc | clang, libc6-dev" usr/bin/pplc usr/bin/ppl-sqlite usr/bin/ppl-mysql usr/bin/ppl-pgsql usr/bin/ppl-tester usr/libexec/pplc usr/share/doc/ppl usr/share/ppl
left=$(find "$all" -type f -o -type l)
if [ -n "$left" ]; then
    echo "deb.sh: no package has $left" >&2
    exit 1
fi
for name in ppl pide ocak ocak-conf mdview; do
    dpkg-deb --root-owner-group --build "/tmp/deb/$name" "/out/${name}_${version}_$arch.deb" >/dev/null
    dpkg-deb -f "/out/${name}_${version}_$arch.deb" Package Depends
done
