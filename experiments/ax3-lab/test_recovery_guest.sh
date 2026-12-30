#!/bin/sh
# Source in a network-isolated ARM QEMU PID 1 after the authenticated boot
# and stop helpers have been defined. Use a new, empty tmpfs for every run.
set -eu
test "$$" = 1 && grep -qw 'uvpnc.full_test=1' /proc/cmdline || exit 91
cd /
mount -t tmpfs -o size=16m,mode=0700 tmpfs /etc/mihomo
cd /etc/mihomo
boot
stop
reserve=native/.uvpnc-boot-space-v1
test "$(stat -c %s "$reserve")" = 524288
test "$(stat -c %b "$reserve")" -ge 1024
sha256sum native/.panel-users.json > /tmp/owner.sha
printf '{"stale":true}' >native/run.json
ln "$reserve" native/other-link
if dd if=/dev/zero of=fill bs=4096 count=5000 2>/tmp/dd.log; then exit 92; fi
grep -q 'No space left' /tmp/dd.log
test "$(df -k /etc/mihomo | tail -1 | awk '{print $4}')" = 0
sha256sum native/active.json native/run.json "$reserve" >/tmp/unchanged.sha
if uvpnc-lab native-prepare >/tmp/refused 2>&1; then exit 93; fi
sha256sum -c /tmp/unchanged.sha
unlink native/other-link
boot
test ! -e "$reserve"
grep -q '"rules":' native/run.json
sha256sum -c /tmp/owner.sha
echo PASS_FULL_BOOT
stop
unlink fill
uvpnc-lab native-prepare
test "$(stat -c %s "$reserve")" = 524288
echo PASS_RESERVE_RECREATED
