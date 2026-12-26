#!/bin/sh
# PID 1 only in a disposable 0.83b QEMU guest with a fresh tmpfs root,
# CONFIG_USER_NS, dummy and TUN. Put repair-native-owner.sh in /tmp,
# append uvpnc.owner_test=1 to the guest kernel command line and pass
# "stock" or "patched" for the installed panel. No external network.
set -eu
test "$$" = 1 && grep -qw 'uvpnc.owner_test=1' /proc/cmdline || exit 2
test -f /tmp/repair-native-owner.sh && test ! -e /etc/mihomo/native || exit 2
case "$1" in stock|patched) ;; *) exit 2 ;; esac
trap 'echo "end rc=$?"; /bin/busybox poweroff -f' EXIT
export PATH=/bin:/usr/sbin:/usr/bin:/sbin:/usr/local/bin UVPNC_NATIVE=1
umask 077
cd /etc/mihomo
image=/usr/local/bin/native-entrypoint.sh
echo 'testuser:x:32001:32001:test:/:/bin/sh' >> /etc/passwd
mkdir -p /usr/local/lib/uvpnc-updates
chown 32001:32001 . "$image" /dev/net/tun /usr/local/lib/uvpnc-updates
cat >/tmp/test-boot <<'INSIDE'
set -eu
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t tmpfs tmpfs /run
ip link set lo up
ip link add eth0 type dummy
ip link set eth0 up
ip addr add 192.0.2.2/24 dev eth0
ip route add default via 192.0.2.1 dev eth0
(
    trap 'kill -TERM 1' EXIT
    for i in $(seq 1 40); do
        sleep 1
        if test -s /run/uvpnc-ready &&
            wget -qO - http://127.0.0.1:9091/api/native/status | grep -q '"version":"0.83b"'; then
            if test "${LIVE_REPAIR:-}" = yes; then
                sha256sum native/active.json native/run.json >/run/before
                sh /tmp/repair-native-owner.sh --repair
                sha256sum -c /run/before
            fi
            echo 'PANEL READY'
            break
        fi
    done
) &
exec /bin/sh /usr/local/bin/native-entrypoint.sh
INSIDE
chmod 755 /tmp/test-boot
normal() { su -s /bin/sh testuser -c 'exec unshare -Urmpfn /bin/sh /tmp/test-boot'; }
privileged() { unshare -mpfn /bin/sh /tmp/test-boot; }
live_repair() { LIVE_REPAIR=yes unshare -mpfn /bin/sh /tmp/test-boot; }
ready() {
    "$1" >/tmp/status 2>&1 || { cat /tmp/status; exit 1; }
    grep -q 'PANEL READY' /tmp/status || { cat /tmp/status; exit 1; }
    echo "PASS $1 boot"
}
repair() { sh /tmp/repair-native-owner.sh "$@"; }
reject() { if "$@"; then echo "Unexpected success: $*"; exit 1; fi; }

ready normal
if test "$1" = patched; then
    sha256sum native/catalog.json >/tmp/catalog-before
    ln native/catalog.json native/active.json.next
fi
ready privileged
stat -c '%n %u:%g %a' native/*.json
if test "$1" = stock; then
    if normal >/tmp/status 2>&1; then exit 1; fi
    cat /tmp/status
    grep -q 'Ошибка чтения конфигурации' /tmp/status
    grep -q 'Ошибка подготовки конфигурации' /tmp/status
    ready privileged
else
    sha256sum -c /tmp/catalog-before
    for f in native/active.json native/run.json; do
        test "$(stat -c %u:%g:%a "$f")" = 32001:32001:600
    done
    ready normal
    # Simulate files previously replaced by the unpatched panel.
    chown 0:0 native/active.json native/run.json
    if normal >/tmp/status 2>&1; then exit 1; fi
    grep -q 'Нет доступа к native/active.json' /tmp/status
    ready privileged
    ready normal
    chown 0:0 native/active.json native/run.json
fi

sha256sum native/*.json >/tmp/before
repair
test "$(stat -c %u native/active.json)" = 0
ln native/run.json /tmp/extra-link
reject repair --repair
unlink /tmp/extra-link
chown 32002:32002 "$image"
reject repair --repair
if test "$1" = patched; then reject uvpnc-lab native-prepare; fi
chown 32001:32001 "$image"
test "$(stat -c %u native/active.json)" = 0
test "$(stat -c %u native/run.json)" = 0
repair --repair
repair --repair
sha256sum -c /tmp/before
ready normal
if test "$1" = stock; then
    ready live_repair
    ready normal
fi
echo "PASS config owner $1"
