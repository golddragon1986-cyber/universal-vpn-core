# Run inside the existing container via RouterOS. Only the supervisor activates the new file.
set -eu
set -o pipefail
umask 077
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
cd /usr/local/lib/uvpnc-updates
fail() { echo "STOP: $*" >&2; exit 1; }
hash() { sha256sum "$1" | cut -d " " -f 1; }
idle() {
  test -s /run/uvpnc-watch && test -s /run/uvpnc-ready || fail "Supervisor is not ready"
  for f in transaction /run/uvpnc-update.json mihomo.rescue panel.rescue mihomo.next mihomo.next.sha256; do
    test ! -e "$f" && test ! -L "$f" || fail "Another update is in progress"
  done
  test "$(hash /mihomo)" = "$1" || fail "Expected the original 0.8b, 0.81b or 0.82b Mihomo"
  current=$(hash /usr/local/bin/uvpnc-lab)
  test "$current" = "$2" || test "$current" = "$3" || test "$current" = "$4" || fail "Expected a stock 0.8b, 0.81b or 0.82b panel"
}
space() {
  need=$2
  set -- $(df -Pk "$1" | tail -1)
  test "$4" -gt "$need" || fail "Not enough space"
}
exec 9<.
flock -n 9 || fail "Preparation already running"
idle "$5" "$6" "$9" "${10}"
for f in panel.next panel.next.sha256; do
  test ! -L "$f" || fail "Unsafe update path"
done
if test -e panel.next.sha256; then
  test -f panel.next && test -f panel.next.sha256 && test "$(cat panel.next.sha256)" = "$7" || fail "Different or incomplete update"
fi
tmp=$(mktemp -d ./stage083.XXXXXXXX)
arc=
clean() {
  if test -n "$arc"; then rm -f "$arc"; fi
  rm -f "$tmp/usr/local/bin/uvpnc-lab" "$tmp/pin"
  rmdir "$tmp/usr/local/bin" "$tmp/usr/local" "$tmp/usr" "$tmp" 2>/dev/null || :
}
trap clean EXIT
trap "exit 1" HUP INT TERM
if test -e panel.next; then
  test -f panel.next && test "$(hash panel.next)" = "$7" || fail "A different panel is staged"
else
  space . "$8"
  space /dev/shm "$(( $2 / 1024 + 1024 ))"
  arc=$(mktemp /dev/shm/uv083.XXXXXXXX)
  echo "Downloading $1 to RAM"
  wget -q -T 100 -Y off -O - "https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.83b/$1" | head -c "$(( $2 + 1 ))" > "$arc" || fail "GitHub download failed"
  test "$(wc -c < "$arc")" -eq "$2" && test "$(hash "$arc")" = "$3" || fail "Invalid archive"
  tar -xOf "$arc" "blobs/sha256/$4" | tar -xzf - -C "$tmp" usr/local/bin/uvpnc-lab || fail "Cannot read OCI layer"
  test "$(hash "$tmp/usr/local/bin/uvpnc-lab")" = "$7" || fail "Invalid panel"
  idle "$5" "$6" "$9" "${10}"
  chmod 755 "$tmp/usr/local/bin/uvpnc-lab"
  ln "$tmp/usr/local/bin/uvpnc-lab" panel.next
fi
if test ! -e panel.next.sha256; then
  printf "%s" "$7" > "$tmp/pin"
  ln "$tmp/pin" panel.next.sha256
fi
sync
echo "Ready. SHA-256 $(echo "$7" | cut -c1-12)"
if test "$current" != "$6"; then
  echo "Components > Panel > Prepared build > Install."
else
  echo "Components > Local updates > Check builds > Panel > Install."
fi
