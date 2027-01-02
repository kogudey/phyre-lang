FROM docker.io/library/debian:trixie
RUN apt-get update -q && DEBIAN_FRONTEND=noninteractive apt-get install -y -q gcc libc6-dev binutils dpkg-dev fakeroot \
    libssl-dev libsqlite3-dev zlib1g-dev
