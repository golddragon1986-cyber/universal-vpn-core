#!/bin/sh
# Only for the disposable, network-isolated test rootfs.
set -eu
test -f /tmp/uvpnc-compat-guest || exit 1
trap 'rc=$?; echo "rc=$rc"; /bin/busybox poweroff -f' EXIT
export PATH=/bin:/usr/sbin:/usr/bin:/sbin:/usr/local/bin
umask 077
cd /etc/mihomo
api=http://127.0.0.1:9091/api/native
cookie=''
owner_pw=''
request(){
 payload=$2
 printf 'POST /api/%s HTTP/1.1\r\nHost: 127.0.0.1:9091\r\nConnection: close\r\nContent-Type: application/json\r\nX-Uvpnc-Auth: 1\r\nCookie: %s\r\nContent-Length: %s\r\n\r\n%s' "$1" "$cookie" "${#payload}" "$payload" | /bin/busybox nc 127.0.0.1 9091 >/tmp/response
}
get_cookie(){
 grep -q '^HTTP/1.1 200' /tmp/response || exit 80
 cookie=$(sed -n 's/^Set-Cookie: \([^;]*\);.*/\1/p' /tmp/response)
 test -n "$cookie" || exit 81
}
authenticate(){
 cookie=''
 if test -z "$owner_pw"; then
   code=$(cat /tmp/uvpnc-setup-code)
   reader_pw="Rr7$(printf %.12s "$code")"
   owner_pw="Aa7$(printf %.12s "$code")"
   request auth/setup '{"code":"'$code'","name":"owner","password":"'$owner_pw'"}'
   get_cookie
   admin=$cookie
   request auth/create '{"name":"viewer","password":"'$reader_pw'","role":"read"}'
   grep -q '^HTTP/1.1 200' /tmp/response || exit 82
   cookie=''
   request auth/login '{"name":"viewer","password":"'$reader_pw'"}'
   get_cookie
   status
   grep -q '"read_only":true' /tmp/status || exit 83
   rev=$(grep -o '"revision":[0-9]*' /tmp/status | head -1 | cut -d : -f2)
   req=$(sed "s/\"revision\":1}/\"revision\":$rev}/" /tmp/wgawg.req)
   sha256sum native/active.json native/.panel-users.json >/tmp/readonly
   request native/edit "$req"
   grep -q '^HTTP/1.1 403' /tmp/response || exit 84
   cookie=''
   request native/edit "$req"
   grep -q '^HTTP/1.1 401' /tmp/response || exit 85
   sha256sum -c /tmp/readonly >/dev/null || exit 86
   echo PASS_IMPORT_ROLES
   cookie=$admin
 else
   request auth/login '{"name":"owner","password":"'$owner_pw'"}'
   get_cookie
 fi
}
status(){ wget -qO /tmp/status --header="Cookie: $cookie" "$api/status" 2>/dev/null; }
boot(){
 uvpnc-lab native-prepare
 /mihomo -d /etc/mihomo -f /etc/mihomo/native/run.json >/tmp/core 2>&1 &
 corepid=$!
 uvpnc-lab native >/tmp/panel 2>&1 &
 panelpid=$!
 i=0
 until wget -qO /dev/null http://127.0.0.1:9091/api/auth/session 2>/dev/null; do
    i=$((i+1)); if test "$i" -gt 100 || ! kill -0 "$panelpid" || ! kill -0 "$corepid"; then exit 2; fi
    sleep 0.2
 done
 authenticate
 status
 echo booted
}
stop(){
 kill -TERM "$panelpid" "$corepid"
 wait "$panelpid" || :
 wait "$corepid" || :
 sleep 0.35
}
post(){
 status
 rev=$(grep -o '"revision":[0-9]*' /tmp/status | head -1 | cut -d : -f2)
 body=$(sed "s/\"revision\":1}/\"revision\":$rev}/" "/tmp/$1")
 endpoint=edit; if test "$1" = discard.req; then endpoint=discard; fi; if test "$1" = apply.req; then endpoint=apply; fi
 request native/"$endpoint" "$body"
 echo "$1 $(head -1 /tmp/response)"
 grep -o '"message":"[^"]*"' /tmp/response || :
}
boot
# In an isolated guest only, pass "rollback" to exercise recovery through
# both API delivery modes. The journal exists only on the disposable rootfs.
if test "${1:-}" = rollback; then
 test ! -e native/router-pending.json && test ! -L native/router-pending.json || exit 31
 test ! -e /etc/mihomo/clients/routeros.json
 gen=$(grep -o '"generation":[0-9]*' native/active.json|head -1|cut -d : -f2)
 rev=$(grep -o '"revision":[0-9]*' /tmp/status | head -1 | cut -d : -f2)
 test -n "$gen" && test -n "$rev"
 first='шаг 1/1, маршрут IPv4, добавление (PUT ip/route, HTTP 400) — RouterOS отклонил запрос'
 printf '{"from":%s,"to":%s,"started":1,"changes":[{"Route":{"network":"203.0.113.44/32","before":null,"after":100}}],"diagnostic":{"initial":"%s"}}' "$gen" "$((gen+1))" "$first" >native/router-pending.json
 body='{"module":"vpn","action":"import","args":{"name":"","enabled":false,"client":"mihomo","text":"vless://00000000-0000-4000-8000-000000000001@hidden-one.example.org:443\nvless://00000000-0000-4000-8000-000000000002@hidden-two.example.org:443"},"id":"0000000000000000","revision":'$rev'}'
 sha256sum native/router-pending.json native/.panel-users.json >/tmp/pending-proof
 request native/edit "$body"
 grep -q '^HTTP/1.1 200' /tmp/response && grep -q '"local_import":true' /tmp/response || exit 40
 sha256sum -c /tmp/pending-proof
 status
 grep -q '"router_pending":true' /tmp/status
 grep -q '"defer_router":true' native/active.json
 test "$(grep -o '"generation":[0-9]*' native/active.json|head -1|cut -d : -f2)" = "$gen"
 echo PASS_LOCAL_VLESS
 stop
 boot
 grep -q '"router_pending":true' /tmp/status
 grep -q '"defer_router":true' native/active.json
 grep -q 'hidden-one.example.org' native/run.json
 echo PASS_PANEL_WITH_PENDING
 rev=$(grep -o '"revision":[0-9]*' /tmp/status | head -1 | cut -d : -f2)
 body=$(printf %s "$body" | sed 's/"enabled":false/"enabled":true/;s/"revision":[0-9]*}/"revision":'$rev'}/')
 sha256sum native/active.json native/.panel-users.json >/tmp/before
 for mode in sync queued; do
  if test "$mode" = sync; then
    request native/edit "$body"
    grep -q '^HTTP/1.1 400' /tmp/response || exit 32
  else
    nonce='0123456789abcdef0123456789abcdef'
    request native/run '{"module":"queue","action":"submit","args":{"path":"native/edit","body":'$body',"nonce":"'$nonce'"}}'
    grep -q '^HTTP/1.1 200' /tmp/response || exit 33
    i=0
    until grep -q '"state":"finished"' /tmp/response; do
      i=$((i+1));test $i -lt 100 || exit 34
      sleep 0.1
      request native/run '{"module":"queue","action":"result","args":{"nonce":"'$nonce'"}}'
    done
  fi

  wget -qO /tmp/events --header="Cookie: $cookie" "$api/events"
  for path in /tmp/response /tmp/events native/events.json; do
    grep -Fq "$first" "$path" || exit 35
    grep -Fq "Повторный откат RouterOS" "$path" || exit 36
    grep -Fq "Не задано подключение к RouterOS" "$path" || exit 37
    if grep -Eq '203[.]0[.]113|hidden-one|hidden-two|vless://|00000000-0000-4000' "$path"; then exit 38;fi
  done
  sha256sum -c /tmp/before
  grep -Fq "$first" native/router-pending.json
  echo PASS "$mode"
 done
 # Emulate an interruption just after publishing a committed generation.
 # Cleanup still requires a fresh review token, even with no REST writes.
 printf '{"from":%s,"to":%s,"started":0,"changes":[]}' "$((gen-1))" "$gen" >native/router-pending.json
 request native/run '{"module":"network","action":"router_audit","args":{},"id":"0000000000000000","revision":'$rev'}'
 grep -q '"recovery":true' /tmp/response
 token=$(grep -o 'undo-[a-f0-9]\{64\}' /tmp/response|head -1)
 test -n "$token"
 request native/edit '{"module":"network","action":"router_restore","args":{"token":"undo-expired"},"id":"0000000000000000","revision":'$rev'}'
 grep -q '^HTTP/1.1 400' /tmp/response && test -f native/router-pending.json || exit 41
 request native/edit '{"module":"network","action":"router_restore","args":{"token":"'$token'"},"id":"0000000000000000","revision":'$rev'}'
 grep -q '"recovered":true' /tmp/response && test ! -e native/router-pending.json || exit 42
 sha256sum -c /tmp/before
 echo PASS_REVIEW_AND_CONFIRM
 stop
 echo PASS config
 exit 0
fi
for caseid in $(cat /tmp/names); do
  core=reject
  if /mihomo -t -d /etc/mihomo -f "/tmp/$caseid.cfg" >/tmp/checked 2>&1; then core=ok; fi
  post "$caseid.req"
  panel=reject
  if grep -q '^HTTP/1.1 200' /tmp/response; then panel=ok; fi
  if test "$panel" = ok && test -f "/tmp/$caseid.del"; then
    post apply.req
    if grep -q '^HTTP/1.1 200' /tmp/response && stop && boot && /mihomo -t -d /etc/mihomo -f native/run.json >/tmp/validated 2>&1; then
      echo "APPLIED $caseid"
      if test -f "/tmp/$caseid.expect"; then
        grep -Fq "$(cat /tmp/$caseid.expect)" native/run.json || { echo "MISMATCH $caseid"; exit 12; }
      fi
      post "$caseid.del"
      post apply.req
      grep -q '^HTTP/1.1 200' /tmp/response || { echo "REMOVE_FAILED $caseid"; exit 13; }
    else
      echo "APPLY_FAILED $caseid"; exit 14
    fi
  fi
  echo "CASE $caseid $core $panel"
  test "$core $panel" = "$(cat /tmp/$caseid.result)" || exit 11
  status; if grep -q '"pending":true' /tmp/status; then post discard.req;fi
done
stop
boot
/mihomo -t -d /etc/mihomo -f native/run.json >/tmp/validated 2>&1
echo PASS_RESTART
stop
echo PASS config
