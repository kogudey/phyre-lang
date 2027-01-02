#!/bin/sh
# In the container of portable.containerfile: ocak with OpenSSL and zlib inside. Only the C
# library is the system's, which ocak needs to load the library of each site.
# /src has the sources, /pplc a static pplc, and /out gets bin/ocak.
set -eu
cp -R /src /b
cd /b/ocak
/pplc -c . --release -o /out/bin/ocak
strip /out/bin/ocak
ln -sf ocak /out/bin/ocakctl
readelf -d /out/bin/ocak | grep NEEDED
echo "the C library has to be $(readelf -V /out/bin/ocak | grep -o 'GLIBC_[0-9.]*' | sort -V | tail -1) or newer"
