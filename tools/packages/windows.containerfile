# For the package for Windows (windows.sh): mingw-w64, with SDL3 and SQLite for it, and what
# the pplc of the container needs for the examples in the book.
FROM docker.io/library/debian:trixie
RUN apt-get update -q && DEBIAN_FRONTEND=noninteractive apt-get install -y -q gcc libc6-dev binutils \
    gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 cmake ninja-build git curl openssl zip unzip ca-certificates \
    libsqlite3-dev libssl-dev zlib1g-dev
COPY tools/windows_sdl.sh tools/windows_sqlite.sh /make/
RUN sh /make/windows_sdl.sh --prefix=/usr/local
RUN sh /make/windows_sqlite.sh --prefix=/usr/local
