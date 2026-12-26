#!/bin/sh
# Probe inside the container network namespace. A dry run installs no rules.
set -eu
if [ "${UVPNC_TCP_INGRESS:-}" = auto ]; then
    if /usr/sbin/nft -c -f - >/dev/null 2>&1 <<'EOF'
table ip uvpnc_probe {
 chain protect {
  type filter hook input priority -5; policy accept;
  ct status dnat counter accept
 }
 chain ingress {
  type nat hook prerouting priority -100; policy accept;
  fib daddr type local return
  tcp dport 80 counter redirect to :19077
 }
}
EOF
    then
        export UVPNC_TCP_INGRESS=redirect
    elif /usr/sbin/iptables-legacy -t nat -S >/dev/null 2>&1 && /usr/sbin/iptables-legacy -t filter -S >/dev/null 2>&1; then
        export UVPNC_TCP_INGRESS=redirect-legacy
    else
        echo "UvpnC: neither nftables nor iptables-legacy is available" >&2
        exit 1
    fi
fi
exec /bin/sh /usr/local/bin/native-entrypoint.sh
