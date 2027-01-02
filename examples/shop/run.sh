#!/bin/sh
# Builds the shop and starts it with ocak, on this computer only: sh run.sh [port [folder]]
# What it keeps goes to run/ in the folder, which is this one when none is given.
# PPLC and OCAK name the programs, when they are not on the PATH.
set -eu
cd "$(dirname "$0")"
port=${1:-8080}
run=${2:-$(pwd)}/run
mkdir -p "$run/builds/shop/shop/current" "$run/logs" "$run/spool"
rm -rf "$run/home"
mkdir "$run/home"
cp -R public "$run/home/"
"${PPLC:-pplc}" -c . --site --release -o "$run/builds/shop/shop/current/site.so"
cat > "$run/ocak.conf" <<END
listen { http: 127.0.0.1:$port }
build_store: $run/builds
log_dir: $run/logs
spool_dir: $run/spool
control_socket: $run/control.sock
user_group shop {
    os_user: $(id -un)
    chroot: $run/home
    vhost {
        name: localhost
        aliases { 127.0.0.1 }
        static_root: /public
        site: shop
        max_body: 8mb
    }
}
END
cd "$run/.."
echo "http://localhost:$port/"
echo "The password of the first admin is in $run/logs/shop/error.log"
exec "${OCAK:-ocak}" serve -c "$run/ocak.conf"
