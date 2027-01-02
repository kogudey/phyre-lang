FROM docker.io/library/almalinux:10
RUN dnf install -y -q gcc glibc-devel binutils findutils diffutils rpm-build systemd-rpm-macros openssl-devel sqlite-devel zlib-devel
