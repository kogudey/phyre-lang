#!/bin/sh
# In the container of rpm.containerfile: the packages for Enterprise Linux 10, Fedora and
# others with their names of libraries. /src has the sources, and /out gets them.
set -eu
version=$(sed -n 's/^version = //p' /src/phyre-lang/selfhost/project.ini | sed 's/-/~/')
sh /src/phyre-lang/tools/packages/regular.sh /tmp/all
mkdir -p /tmp/rpm
rpmbuild -bb --quiet --define "_topdir /tmp/rpm" --define "ppl_version $version" --define "debug_package %{nil}" \
    /src/phyre-lang/tools/packages/ppl.spec
cp /tmp/rpm/RPMS/*/*.rpm /out/
for f in /out/*.rpm; do
    echo "$(basename "$f"): $(rpm -qpR "$f" | grep -v '^rpmlib\|GLIBC\|ld-linux' | sort -u | tr '\n' ' ')"
done
