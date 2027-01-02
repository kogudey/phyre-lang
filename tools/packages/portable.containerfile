# For ocak in the .tar.gz (portable.sh): an old C library, so that it runs on newer ones.
FROM docker.io/library/ubuntu:20.04
RUN apt-get update -q && DEBIAN_FRONTEND=noninteractive apt-get install -y -q gcc libc6-dev binutils make perl curl \
    ca-certificates zlib1g-dev
COPY tools/packages/openssl.sh /make/
RUN sh /make/openssl.sh
# Without the shared form the linker takes the static one.
RUN rm -f /usr/lib/x86_64-linux-gnu/libz.so
# This C library has dlopen and threads in libraries of their own, which have to come after
# OpenSSL: `-lcrypto` finds this script and with it all three.
RUN echo 'INPUT ( /usr/local/lib/libcrypto.a -ldl -lpthread )' > /usr/local/lib/libcrypto.so
