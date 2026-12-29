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
 until test -s /run/uvpnc-ready && test -s /tmp/uvpnc-setup-code; do
   i=$((i+1));test $i -lt 65 || exit 81;sleep 1
 done
 report(){ printf "REPORT $1 ";base64 "$2" | tr -d '\n';echo; }
 cookie=''
 request(){
   data=$4; auth=''
   if test "$3" = 9091; then auth=$cookie; fi
   printf '%s %s HTTP/1.1\r\nHost: 127.0.0.1:%s\r\nConnection: close\r\nContent-Type: application/json\r\nX-Uvpnc-Auth: 1\r\nCookie: %s\r\nContent-Length: %s\r\n\r\n%s' "$1" "$2" "$3" "$auth" "${#data}" "$data" | /bin/busybox nc 127.0.0.1 "$3" >/tmp/res
   head -1 /tmp/res; tail -n 1 /tmp/res >/tmp/result
 }
 get_status(){ wget -qO "$1" --header="Cookie: $cookie" "$api/status"; }
 request GET /api/native/status 9091 ''
 grep -q '^HTTP/1.1 401' /tmp/res
 code=$(/bin/cat /tmp/uvpnc-setup-code)
 owner_pw="Aa7$(printf %.12s "$code")"
 reader_pw="Rr7$(printf %.12s "$code")"
 request POST /api/auth/setup 9091 '{"code":"'$code'","name":"owner","password":"'$owner_pw'"}'
 cookie=$(sed -n 's/^Set-Cookie: \([^;]*\);.*/\1/p' /tmp/res)
 test -n "$cookie" && test ! -e /tmp/uvpnc-setup-code || exit 84
 test "$(stat -c %a native/.panel-users.json)" = 600
 if grep -q "$code" native/.panel-users.json; then exit 85; fi
 wget -qO /tmp/ready --header="Cookie: $cookie" "$api/upgrade-check"
 grep -q '"ready":true' /tmp/ready
 wget -qO /tmp/guest http://127.0.0.1:9091/api/auth/view
 grep -q '"ip":"127.0.0.1"' /tmp/guest
 grep -q '192.0.2.9/32' /tmp/guest
 if grep -Eq '192.0.2.35|123456789|quick_setup_id|rule_book|connections' /tmp/guest; then exit 86; fi
 wget -qO /tmp/home http://127.0.0.1:9091/api/auth/home
 grep -q '"scenario":' /tmp/home
 if grep -Eq '192.0.2.35|123456789|"rules"|connections|clients' /tmp/home; then exit 87; fi
 wget -qO /tmp/overview http://127.0.0.1:9091/api/auth/overview
 grep -q '"system":' /tmp/overview
 grep -q '"connections":' /tmp/overview
 if grep -Eq '192.0.2.35|"channels"|"clients"|rule_book|quick_setup_id' /tmp/overview; then exit 88; fi
 wget -qO /tmp/public http://127.0.0.1:9091/
 grep -q 'id="guest-home"' /tmp/public
 grep -q 'id="sr-main"' /tmp/public
 grep -q 'id="scenario-editor"' /tmp/public
 if grep -Eq 'id="draft-save"|id="draft-apply"' /tmp/public; then exit 90; fi
 if grep -Eq 'id="sections"|id="usage-kind"|id="home-routes"' /tmp/public; then exit 89; fi
 wget -qO /tmp/guest-js http://127.0.0.1:9091/assets/guest.js
 grep -q 'function charts(' /tmp/guest-js
 grep -q 'function renderRules(' /tmp/guest-js
 grep -q 'function conditionEditor(' /tmp/guest-js
 echo 'PASS local access'
 owner=$cookie
 request POST /api/auth/create 9091 '{"name":"viewer","password":"'$reader_pw'","role":"read"}'
 grep -q '^HTTP/1.1 200' /tmp/res
 cookie=''
 request POST /api/auth/login 9091 '{"name":"viewer","password":"'$reader_pw'"}'
 cookie=$(sed -n 's/^Set-Cookie: \([^;]*\);.*/\1/p' /tmp/res)
 test -n "$cookie" || exit 91
 wget -qO /tmp/reader --header="Cookie: $cookie" http://127.0.0.1:9091/
 grep -q 'id="sections"' /tmp/reader
 wget -qO /tmp/read-controls --header="Cookie: $cookie" http://127.0.0.1:9091/assets/reader.js
 get_status /tmp/read-status
 grep -q '"read_only":true' /tmp/read-status
 if grep -Eq 'quick_setup_id|pbkdf2_sha256' /tmp/read-status; then exit 92; fi
 rev=$(grep -o '"revision":[0-9]*' /tmp/read-status|head -1|cut -d : -f2)
 sha256sum native/active.json native/run.json native/.panel-users.json >/tmp/unchanged
 for choice in network/routes_page scenario/inspect corelog/logs system/components diagnostics/connections queue/events speed/status; do
   request POST /api/native/run 9091 '{"module":"'${choice%/*}'","action":"'${choice#*/}'","args":{"key":"0000000000000000","page":1,"query":"","source":""},"id":"0000000000000000","revision":'$rev'}'
   grep -q '^HTTP/1.1 200' /tmp/res || { echo "read failed $choice"; exit 93; }
 done
 for choice in network/flush queue/submit corelog/settings system/backup system/clear upgrade/install vpn/subscription_address speed/start; do
   request POST /api/native/run 9091 '{"module":"'${choice%/*}'","action":"'${choice#*/}'","args":{},"id":"0000000000000000","revision":'$rev'}'
   grep -q '^HTTP/1.1 403' /tmp/res || exit 94
 done
 request POST /api/native/apply 9091 '{"id":"0000000000000000","revision":'$rev'}'
 grep -q '^HTTP/1.1 403' /tmp/res
 sha256sum -c /tmp/unchanged
 cookie=$owner
 echo 'PASS read-only native panel'
 report run native/run.json
 get_status /tmp/status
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
 get_status /tmp/preview
 report draft /tmp/preview
 rev=$(grep -o '"revision":[0-9]*' /tmp/preview|head -1|cut -d : -f2)
 request POST /api/native/apply 9091 '{"id":"0000000000000000","revision":'$rev'}'
 cat /tmp/result; echo
 sleep 1
 get_status /tmp/next
 report next /tmp/next
 wget -qO /tmp/trace2 --header="Content-Type: application/json" --post-data='{"ip":"192.0.2.9","port":18080,"network":"tcp"}' "$core/connections/uvpnc-trace"
 report trace2 /tmp/trace2
 wget -qO /tmp/flows2 "$core/connections"
 report flows2 /tmp/flows2
 sleep 3
 wc -c /tmp/download /tmp/received
 i=0
 until get_status /tmp/status && grep -q '"rule_ids":{' /tmp/status; do
   i=$((i+1));test $i -lt 65 || exit 83;sleep 1
 done
 report saved native/traffic.json
 report after /tmp/status
 echo 'PASS 093'
) &
trap - EXIT
exec /bin/sh /usr/local/bin/native-entrypoint.sh
