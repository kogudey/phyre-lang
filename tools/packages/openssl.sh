#!/bin/sh
# In a container: OpenSSL as static libraries only, in /usr/local. Long-term support until 2030.
set -eu
version=3.5.10
sum=809c73022dfbda5dc7c6c6908cb838d59cbbace61c02f4e6b5cbf0b3c456ca03
cd /tmp
curl -sSfL -o openssl.tar.gz "https://github.com/openssl/openssl/releases/download/openssl-$version/openssl-$version.tar.gz"
echo "$sum  openssl.tar.gz" | sha256sum -c -
tar xf openssl.tar.gz
cd "openssl-$version"
# The certificates and settings are those of the system, which has them in /etc/ssl.
./Configure --prefix=/usr/local --libdir=lib --openssldir=/etc/ssl no-shared no-module no-tests no-apps no-docs no-zlib no-zstd no-brotli >/dev/null
make -s -j "$(nproc)" build_libs >/dev/null
make -s install_dev >/dev/null
mkdir -p /usr/local/share/licenses/openssl
cp LICENSE.txt /usr/local/share/licenses/openssl/
rm -rf "/tmp/openssl-$version" /tmp/openssl.tar.gz
