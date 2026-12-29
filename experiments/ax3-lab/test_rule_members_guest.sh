#!/bin/sh
# Only for an isolated, disposable QEMU guest with a fresh data volume.
set -eu
test "$UVPNC_RULE_MEMBERS_TEST" = 1 || exit 78
test ! -e /etc/mihomo/native/active.json || exit 78
test -e /sys/class/net/uvpn-main-veth || exit 78
export HOME=/root PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin TZ=Europe/Moscow UVPNC_NATIVE=1
cd /etc/mihomo
(
 set -eu
 trap 'rc=$?; echo "TEST rc=$rc"; /bin/busybox poweroff -f' EXIT
 api=http://127.0.0.1:9091/api/native
 i=0
 until test -s /run/uvpnc-ready && wget -qO /tmp/ready "$api/upgrade-check" && grep -q '"ready":true' /tmp/ready; do
   i=$((i+1));test $i -lt 65 || exit 81;sleep 1
 done
 report(){ printf "REPORT $1 ";base64 "$2" | tr -d '\n';echo; }
 request(){
   wget -qO /tmp/status "$api/status"
   rev=$(grep -o '"revision":[0-9]*' /tmp/status | head -1 | cut -d : -f2)
   data='{"id":"0000000000000000","revision":'$rev','$2'}'
   printf 'POST /api/native/%s HTTP/1.1\r\nHost: 127.0.0.1:9091\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: %s\r\n\r\n%s' "$1" "${#data}" "$data" | /bin/busybox nc 127.0.0.1 9091 >/tmp/res
   head -1 /tmp/res
   tail -n 1 /tmp/res >/tmp/result
   if ! head -1 /tmp/res | grep -q '200';then cat /tmp/result;exit 82;fi
 }
 request edit '"module":"network","action":"replace","args":{"kind":"clients","rows":[{"id":"pc","address":"10.0.0.35","route":"SCENARIO:5ef5ef0364b6939c:DIRECT","name":"PC","enabled":true},{"id":"office","address":"10.0.0.0/24","route":"SCENARIO:5ef5ef0364b6939c:DIRECT","name":"Office","enabled":true}]}'
 request edit '"module":"network","action":"replace","args":{"kind":"rules","rows":[{"id":"pc-only","members":["pc"],"name":"PC only","condition":{"kind":"DOMAIN-SUFFIX","value":"demo.example.org"},"target":"REJECT","enabled":true,"dns_answer":"real-ip"},{"id":"shared","name":"Shared","condition":{"kind":"DOMAIN-SUFFIX","value":"demo.example.org"},"target":"REJECT","enabled":true},{"id":"mixed","members":["*","office"],"name":"Mixed","condition":{"kind":"DST-PORT","value":"8443"},"target":"REJECT","enabled":true}]}'
 request run '"module":"scenario","action":"inspect","args":{"client":"pc","key":"5ef5ef0364b6939c"}'
 report pc /tmp/result
 request run '"module":"scenario","action":"inspect","args":{"client":"office","key":"5ef5ef0364b6939c"}'
 report office /tmp/result
 request apply '"allow_capture":true'
 sleep 2
 wget -qO /tmp/ready "$api/upgrade-check"
 grep -q '"ready":true' /tmp/ready
 wget -qO /tmp/status "$api/status"
 report applied /tmp/status
 for who in pc office; do
   request run '"module":"network","action":"domains","args":{"key":"5ef5ef0364b6939c","client":"'$who'","refresh":true}'
   report domains$who /tmp/result
 done
 request run '"module":"network","action":"domains","args":{"key":"0000000000000000","client":"*","refresh":true}'
 report domainsmain /tmp/result
 request edit '"module":"network","action":"replace","args":{"kind":"routes","rows":[{"id":"private","members":["pc"],"name":"PC","network":"9.9.9.0/24","metric":77,"target":"REJECT","enabled":true},{"id":"main","name":"Common","network":"9.9.9.0/24","metric":88,"target":"DIRECT","enabled":true}]}'
 for who in pc office '*'; do
    request run '"module":"network","action":"routes_page","args":{"client":"'$who'","query":"9.9.9.0/24","page":1}'
    if test "$who" = '*';then report routesmain /tmp/result;else report routes$who /tmp/result;fi
 done
 request apply '"allow_capture":true'
 sleep 1
 trace(){
   request run '"module":"diagnostics","action":"trace","args":{"client":"'$1'","destination":"demo.example.org","ip":"203.0.113.1","port":'$2',"network":"tcp"}'
   report "$3" /tmp/result
 }
 trace 10.0.0.35 443 pc443
 trace 10.0.0.36 443 office443
 trace 10.0.0.36 8443 office8443
 trace 192.168.9.9 443 shared443
 request edit '"module":"network","action":"upsert","args":{"kind":"rules","row":{"id":"pc-only","members":["office"],"name":"Office now","condition":{"kind":"DOMAIN-SUFFIX","value":"demo.example.org"},"target":"REJECT","enabled":true,"dns_answer":"real-ip"}}'
 request apply '"allow_capture":true'
 sleep 1
 trace 10.0.0.35 443 movedpc
 trace 10.0.0.36 443 movedoffice
 echo 'PASS 093'
) &
exec /bin/sh /usr/local/bin/native-entrypoint.sh
