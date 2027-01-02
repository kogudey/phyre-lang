# For the static programs of the .tar.gz (static.sh).
FROM docker.io/library/debian:trixie
RUN apt-get update -q && DEBIAN_FRONTEND=noninteractive apt-get install -y -q gcc libc6-dev binutils make perl curl cmake git \
    ca-certificates libsqlite3-dev zlib1g-dev libx11-dev libxext-dev libxcursor-dev libxi-dev libxrandr-dev libxfixes-dev \
    libxrender-dev libxcb1-dev
COPY tools/packages/openssl.sh tools/linux_sdl.sh /make/
RUN sh /make/openssl.sh
RUN sh /make/linux_sdl.sh --prefix=/usr/local
