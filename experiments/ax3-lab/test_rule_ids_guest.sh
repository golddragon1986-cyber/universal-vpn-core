#!/bin/sh
# Run only in a disposable, isolated QEMU guest with a fresh UvpnC volume.
set -eu
test "$UVPNC_RULE_ID_TEST" = 1 || exit 78
test ! -e /etc/mihomo/native/active.json || exit 78
test -e /sys/class/net/uvpn-main-veth || exit 78
export HOME=/root PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin TZ=Europe/Moscow UVPNC_NATIVE=1
cd /etc/mihomo
trap 'rc=$?; echo "BOOT rc=$rc"; /bin/busybox poweroff -f' EXIT
/usr/local/bin/uvpnc-lab native-prepare
echo '{"clients":{"192.0.2.35":{"download":123456789,"upload":234567}},"rules":{"IP-CIDR":{"download":7700,"upload":88}},"since":1777700000}' > native/traffic.json
sed -i 's@"overrides":null@"overrides":{"0000000000000000":{"mode":"redir-host","upstreams":["https://1.1.1.1/dns-query","https://8.8.8.8/dns-query"],"rules":[],"routing":["IP-CIDR,192.0.2.8/32,DIRECT,no-resolve","IP-CIDR,192.0.2.9/32,DIRECT,no-resolve","MATCH,DIRECT"],"fallback":"inherit","rule_keys":{"rows":["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"],"extra":[]}}}@' native/active.json
grep -q '192.0.2.9' native/active.json
(
 set -eu
 trap 'rc=$?; echo "TEST rc=$rc"; /bin/busybox poweroff -f' EXIT
 api=http://127.0.0.1:9091/api/native
 core=http://127.0.0.1:9090
 i=0
 until test -s /run/uvpnc-ready && wget -qO /tmp/ready "$api/upgrade-check" && grep -q '"ready":true' /tmp/ready; do
   i=$((i+1));test $i -lt 65 || exit 81;sleep 1
 done
 report(){ printf "REPORT $1 ";base64 "$2" | tr -d '\n';echo; }
 request(){ data=$4; printf '%s %s HTTP/1.1\r\nHost: 127.0.0.1:%s\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: %s\r\n\r\n%s' "$1" "$2" "$3" "${#data}" "$data" | /bin/busybox nc 127.0.0.1 "$3" >/tmp/res; head -1 /tmp/res; tail -n 1 /tmp/res >/tmp/result; }
 report run native/run.json
 wget -qO /tmp/status "$api/status"
 report before /tmp/status
 grep -q '"rule_book"' /tmp/status
 wget -qO /tmp/trace --header="Content-Type: application/json" --post-data='{"ip":"192.0.2.9","port":18080,"network":"tcp"}' "$core/connections/uvpnc-trace"
 report trace /tmp/trace
 ip addr add 192.0.2.9/32 dev lo
 request PATCH /configs 9090 '{"mixed-port":17894}'
 sleep 1
 netstat -lnt | grep ':17894 '
 (sleep 3; dd if=/dev/zero bs=1024 count=32 2>/dev/null; sleep 24) | /bin/busybox nc -l -p 18080 >/tmp/received &
 sleep 1
 (printf 'CONNECT 192.0.2.9:18080 HTTP/1.1\r\nHost: 192.0.2.9:18080\r\n\r\n'; sleep 1; dd if=/dev/zero bs=1024 count=16 2>/dev/null; sleep 25) | /bin/busybox nc 127.0.0.1 17894 >/tmp/download &
 sleep 4
 wget -qO /tmp/conns "$core/connections"
 report flows /tmp/conns
 wget -qO /tmp/meter "$core/connections/uvpnc-meter"
 report meter /tmp/meter
 rev=$(grep -o '"revision":[0-9]*' /tmp/status|head -1|cut -d : -f2)
 request POST /api/native/run 9091 '{"module":"diagnostics","action":"connections","args":{},"id":"0000000000000000","revision":'$rev'}'
 report rows /tmp/result
 request POST /api/native/draft 9091 '{"id":"0000000000000000","revision":'$rev',"settings":{"mode":"redir-host","upstreams":["https://1.1.1.1/dns-query","https://8.8.8.8/dns-query"],"rules":[],"routing":["IP-CIDR,192.0.2.9/32,DIRECT,no-resolve","IP-CIDR,192.0.2.8/32,DIRECT,no-resolve","MATCH,DIRECT"],"fallback":"inherit","rule_keys":{"rows":["bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"],"extra":[]}}}'
 cat /tmp/result; echo
 wget -qO /tmp/preview "$api/status"
 report draft /tmp/preview
 rev=$(grep -o '"revision":[0-9]*' /tmp/preview|head -1|cut -d : -f2)
 request POST /api/native/apply 9091 '{"id":"0000000000000000","revision":'$rev'}'
 cat /tmp/result; echo
 sleep 1
 wget -qO /tmp/next "$api/status"
 report next /tmp/next
 wget -qO /tmp/trace2 --header="Content-Type: application/json" --post-data='{"ip":"192.0.2.9","port":18080,"network":"tcp"}' "$core/connections/uvpnc-trace"
 report trace2 /tmp/trace2
 wget -qO /tmp/flows2 "$core/connections"
 report flows2 /tmp/flows2
 sleep 3
 wc -c /tmp/download /tmp/received
 i=0
 until wget -qO /tmp/status "$api/status" && grep -q '"rule_ids":{' /tmp/status; do
   i=$((i+1));test $i -lt 65 || exit 83;sleep 1
 done
 report saved native/traffic.json
 report after /tmp/status
 echo 'PASS 093'
) &
trap - EXIT
exec /bin/sh /usr/local/bin/native-entrypoint.sh
