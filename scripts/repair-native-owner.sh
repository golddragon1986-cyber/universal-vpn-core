#!/bin/sh
# For an already running, trusted 0.83b container. Read-only unless --repair.
set -eu
export PATH=/bin:/usr/bin:/sbin:/usr/sbin
stop() { echo "STOP - $*" >&2; exit 1; }
case "$#:$*" in
    0:) repair=no ;;
    1:--repair) repair=yes ;;
    *) stop "Usage: sh repair-native-owner.sh [--repair]" ;;
esac
image=/usr/local/bin/native-entrypoint.sh
root=/etc/mihomo/native
for d in /etc/mihomo "$root"; do
    test -d "$d" && test ! -L "$d" || stop "Unexpected directory $d"
done
cd "$root"
id
stat -c '%n %u:%g %a' "$image" . catalog.json active.json run.json
if test -f traffic.json && test ! -L traffic.json; then
    stat -c '%n %u:%g %a (counters, not changed by this script)' traffic.json
fi
for f in "$image" catalog.json active.json run.json; do
    test -f "$f" && test ! -L "$f" && test -s "$f" && test "$(stat -c %h "$f")" = 1 ||
        stop "Expected a non-empty regular file with one link at $f"
done
owner=$(stat -c %u:%g "$image")
test "$(stat -c %a "$image")" = 755 &&
    test "$(stat -c %u:%g:%a .)" = "$owner:700" &&
    test "$(stat -c %u:%g:%a catalog.json)" = "$owner:600" ||
    stop "Image, native directory and catalog do not agree"
for f in active.json run.json; do
    actual=$(stat -c %u:%g:%a "$f")
    test "$actual" = "$owner:600" || test "$actual" = 0:0:600 ||
        stop "Unexpected owner or mode for $f"
done
if test "$(stat -c %u:%g active.json)" = "$owner" && test "$(stat -c %u:%g run.json)" = "$owner"; then
    echo "OK - owners already match"
    exit 0
fi
case "$owner" in
    0:*|*:0|65534:*|*:65534|4294967295:*|*:4294967295) stop "Cannot identify the original owner" ;;
esac
test "$(id -u)" = 0 || stop "Unexpected process user"
for f in active.json.next run.json.next router-pending.json /run/uvpnc-update.json /usr/local/lib/uvpnc-updates/transaction; do
    test ! -e "$f" && test ! -L "$f" || stop "Pending operation or stale file $f"
done
if test "$repair" = no; then
    echo "CHECK - owner mismatch, expected $owner. No changes made."
    exit 0
fi

# Pin both inodes before making changes. Never follow a replacement path in chown.
exec 3<active.json 4<run.json
check_fd() {
    test "$(stat -Lc %d:%i:%h:%a "/proc/self/fd/$1")" = "$(stat -c %d:%i:1:600 "$2")" ||
        stop "File changed during repair: $2"
    seen=$(stat -Lc %u:%g "/proc/self/fd/$1")
    test "$seen" = 0:0 || test "$seen" = "$owner" || stop "Unexpected owner for $2"
}
check_fd 3 active.json
check_fd 4 run.json
for fd in 4 3; do
    if test "$(stat -Lc %u:%g "/proc/self/fd/$fd")" = 0:0; then
        chown "$owner" "/proc/self/fd/$fd" || stop "Cannot restore ownership. Check both files."
    fi
done
check_fd 3 active.json
check_fd 4 run.json
for f in active.json run.json; do
    test "$(stat -c %u:%g:%a "$f")" = "$owner:600" || stop "Verify $f"
done
echo "OK - both files belong to $owner with mode 600"
