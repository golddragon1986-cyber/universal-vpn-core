#!/bin/sh
# One-client, IPv4-only experiment. Run in the UvpnC network namespace.
set -eu

client=${2:-}
state=/run/uvpnc-tproxy-tcp-test
api=http://127.0.0.1:9090/configs
die() { echo "$*" >&2; exit 1; }
patch() {
    body="{\"tproxy-port\":$1}"
    reply=$(printf 'PATCH /configs HTTP/1.1\r\nHost: 127.0.0.1:9090\r\nContent-Type: application/json\r\nContent-Length: %s\r\nConnection: close\r\n\r\n%s' "${#body}" "$body" |
        timeout 5 nc 127.0.0.1 9090 | head -n 1)
    case "$reply" in *' 204 '*) ;; *) die "Mihomo rejected TProxy port $1" ;; esac
}
listener() {
    netstat -lnt | grep -Eq '127\.0\.0\.1:19076[[:space:]]'
}
rules() {
    cat <<EOF
table ip uvpnc_tcp_test {
 chain ingress {
  type filter hook prerouting priority -150; policy accept;
  iifname != "uvpn-main-veth" return
  ip saddr != $client return
  ip protocol != tcp return
  tcp dport 53 return
  ip daddr { 0.0.0.0/8, 10.0.0.0/8, 127.0.0.0/8, 169.254.0.0/16, 172.16.0.0/12, 192.168.0.0/16, 224.0.0.0/3 } return
  fib daddr type local return
  socket transparent 1 counter meta mark set 0x5543 accept
  tcp flags & (syn | ack | fin | rst) == syn tproxy to 127.0.0.1:19076 counter meta mark set 0x5543 accept
 }
}
EOF
}
cleanup() {
    # Remove only objects created by this invocation, in reverse order.
    if test -f "$state/nft"; then
        if nft list table ip uvpnc_tcp_test >/dev/null 2>&1; then
            nft delete table ip uvpnc_tcp_test
        fi
        rm "$state/nft"
    fi
    if test -f "$state/rule"; then
        ip -4 rule del pref 8098 iif uvpn-main-veth fwmark 0x5543 lookup 207
        rm "$state/rule"
    fi
    if test -f "$state/route"; then
        ip -4 route del local 0.0.0.0/0 dev lo table 207
        rm "$state/route"
    fi
    if test -f "$state/port"; then
        if listener; then patch 0; fi
        rm "$state/port"
    fi
    rmdir "$state"
}
case "${1:-}" in
    status)
        ip -4 rule show
        ip -4 route show table 207
        nft list table ip uvpnc_tcp_test
        listener
        exit ;;
    off)
        test -d "$state" || die 'No active test'
        cleanup
        echo 'TCP test off'
        exit ;;
    check|on) ;;
    *) die 'Usage: tproxy-tcp-test.sh check|on <LAN IPv4> or status|off' ;;
esac
printf '%s\n' "$client" | awk -F. '
    NF!=4 {exit 1}
    {for(i=1;i<=4;i++) if($i!~/^(0|[1-9][0-9]?[0-9]?)$/ || $i>255) exit 1}
    !($1==10 || ($1==172 && $2>=16 && $2<=31) || ($1==192 && $2==168)) {exit 1}
    END {if(NR!=1)exit 1}
' || die 'A single private IPv4 address is required'
test ! -e "$state" || die 'Test already active'
ip -4 rule show | grep -q '8099:.*iif uvpn-main-veth lookup 206' || die 'No VETH ingress'
ip -4 route show table 206 | grep -q 'default dev Meta' || die 'No TUN route'
ip -4 rule show | grep -Eq '^8098:|lookup 207($| )|fwmark 0x5543' && die 'Policy in use'
test -z "$(ip -4 route show table 207 2>/dev/null || :)" || die 'Table in use'
nft list tables | grep -q 'table ip uvpnc_tcp_test$' && die 'Test table in use'
cfg=$(wget -qO- "$api")
echo "$cfg" | grep -q '"allow-lan":false' || die 'Local listener required'
echo "$cfg" | grep -q '"tproxy-port":0' || die 'Existing TProxy configuration'
netstat -lntu | grep -Eq ':19076[[:space:]]' && die 'Port in use'
rules | nft -c -f -
if test "$1" = check; then echo 'TCP test configuration checked'; exit; fi
umask 077
mkdir "$state"
trap 'trap - EXIT; cleanup' EXIT
touch "$state/port"
patch 19076
listener || die 'TCP listener unavailable'
ip -4 route add local 0.0.0.0/0 dev lo table 207
touch "$state/route"
ip -4 rule add pref 8098 iif uvpn-main-veth fwmark 0x5543 lookup 207
touch "$state/rule"
rules | nft -f -
touch "$state/nft"
ip -4 rule show | grep -q '8098:.*lookup 207' || die 'Policy unavailable'
nft list table ip uvpnc_tcp_test | grep -q 'tproxy' || die 'Rule unavailable'
trap - EXIT
echo "TCP test on for $client"
