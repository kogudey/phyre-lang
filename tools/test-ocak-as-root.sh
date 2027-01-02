#!/bin/bash
# Runs ocak's tests as root without being root: in user namespaces, each with a cgroup of
# its own from the user's systemd. Some tests check what ocak does only as root (it shuts its
# processes in, and builds uploads) and say that they are skipped otherwise.
#
#     tools/test-ocak-as-root.sh TEST_PROGRAM [TEST…]
#
# TEST_PROGRAM is the built test, target/release/deps/ocak-…; PPLC_TEST_BIN names the
# compiler. It needs a line for the user in /etc/subuid and /etc/subgid. All groups of the
# tests have the same name and so the same cgroup: they run in eight parts, one test at a
# time in each.
set -u
if [ "${1:-}" = --inside ]; then
    program=$2
    shift 2
    mount -t cgroup2 none /sys/fs/cgroup || exit 9
    mkdir /sys/fs/cgroup/tests
    echo $$ > /sys/fs/cgroup/tests/cgroup.procs
    echo "+cpu +memory +pids" > /sys/fs/cgroup/cgroup.subtree_control || exit 9
    # Each part builds its own ocak.
    mount -t tmpfs none "$(dirname "$(dirname "$(dirname "$program")")")/tmp" || exit 9
    exec unshare --pid --fork --mount-proc timeout 280 "$program" --exact --test-threads=1 "$@"
fi
program=$(realpath "$1")
shift
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
if [ $# -gt 0 ]; then printf '%s\n' "$@"; else "$program" --list 2>/dev/null | sed -n 's/: test$//p'; fi > "$work/names"
split -n r/8 "$work/names" "$work/part."
for f in "$work"/part.*; do
    [ -s "$f" ] || continue
    systemd-run --user --scope -q -p Delegate=yes unshare --user --map-root-user --map-auto --mount --cgroup \
        bash "$(realpath "$0")" --inside "$program" $(cat "$f") > "$f.log" 2>&1 &
done
wait
sed '/^test result/d' "$work"/*.log | grep -E '^test |skipped' | sort
if grep -L '^test result: ok' "$work"/*.log | grep -q .; then
    for f in $(grep -L '^test result: ok' "$work"/*.log); do grep -v ' ok$' "$f"; done
    exit 1
fi
