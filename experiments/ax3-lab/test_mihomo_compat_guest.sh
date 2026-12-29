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
   owner_pw="isolated-owner-$code"
   request auth/setup '{"code":"'$code'","name":"owner","password":"'$owner_pw'"}'
   get_cookie
   admin=$cookie
   request auth/create '{"name":"viewer","password":"reader-'$code'","role":"read"}'
   grep -q '^HTTP/1.1 200' /tmp/response || exit 82
   cookie=''
   request auth/login '{"name":"viewer","password":"reader-'$code'"}'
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
