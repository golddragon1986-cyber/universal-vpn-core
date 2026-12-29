{
:local one [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $one]!=1 || [/container get $one image-id]!="54ad99863cff0512e334625f73a83d52d948f1a62b0eba6b75cd621dce86582c") do={:error "Expected UvpnC 0.93b amd64-upx, check architecture and Full/UPX"}
:if ([:len [/disk find where slot="uvpn-upgrade"]]>0 || [:len [/container find where "downloading/extracting"=yes]]>0) do={:error "Container task in progress"}
:local m [/container mounts find where list=[:tostr [/container get $one mountlists]] and dst="/etc/mihomo" and mode=rw]
:if ([:len $m]!=1) do={:error "No unique data mount"}
:local folder [:tostr [/container mounts get $m src]]
:if ([:pick $folder 0 1]="/") do={:set folder [:pick $folder 1 [:len $folder]]}
:local fileName ($folder . "/uvpnc-fix1-mihomo")
:if ([:len [/file find where name=$fileName and size=13881240]]!=1) do={:error ("Upload uvpnc-fix1-mihomo into " . $folder)}
:if ([/system resource get free-memory]<100663296) do={:error "Ensure at least 96 MiB of free RAM"}
:put "Check 30 MiB free on the root disk. Wait for FIX1-READY before installing."
/container shell $one cmd="/bin/sh -c 'set -eu; umask 077; d=/usr/local/lib/uvpnc-updates; r=/dev/shm/uvpnc-updates; v=/usr/local/lib/uvpnc-updates; k=mihomo; src=/etc/mihomo/uvpnc-fix1-mihomo; live=/mihomo; want=a43635801872402cf9df415d0058a1c2ce99257a5eb36f3fdf8c982d46e025e1; old=ac74ebe8536bebecf278aad38bf94040c4c3665613973fc94c00a68c1134610e; test -f \"\$src\" && test ! -L \"\$src\" || exit 10; test ! -e /run/uvpnc-update.json; test ! -e \"\$d/transaction\"; test -s /run/uvpnc-ready; test -d \"\$d\"; test ! -L \"\$d\"; test -d \"\$r\"; test ! -L \"\$r\"; test \"\$(id -u)\" = \"\$(stat -c %u \"\$v\")\"; test \"\$(stat -c %a \"\$v\")\" = 700; test -f \"\$live\"; test ! -L \"\$live\"; echo \"\$old  \$live\" | sha256sum -c -; echo \"\$want  \$src\" | sha256sum -c -; for t in \"\$r/\$k.next\" \"\$d/\$k.next\" \"\$v/\$k.fix1\" \"\$d/\$k.rescue\"; do test ! -e \"\$t\"; test ! -L \"\$t\"; test ! -e \"\$t.sha256\"; test ! -L \"\$t.sha256\"; done; echo \"8ce1bdec2153ce716ba682b5dee20ef7d78aff2022a0eedc9af4a74c4c3ab206  /usr/local/bin/uvpnc-lab\" | sha256sum -c -; cp \"\$src\" \"\$v/\$k.fix1\"; chmod 755 \"\$v/\$k.fix1\"; echo \"\$want  \$v/\$k.fix1\" | sha256sum -c -; printf %s \"\$want\" > \"\$v/\$k.fix1.sha256\"; chmod 600 \"\$v/\$k.fix1.sha256\"; mv -n \"\$v/\$k.fix1.sha256\" \"\$v/\$k.next.sha256\"; test ! -e \"\$v/\$k.fix1.sha256\"; mv -n \"\$v/\$k.fix1\" \"\$v/\$k.next\"; test ! -e \"\$v/\$k.fix1\"; echo \"\$want  \$v/\$k.next\" | sha256sum -c -; test \"\$(cat \"\$v/\$k.next.sha256\")\" = \"\$want\"; echo \"FIX1-READY mihomo a43635801872\"; sleep 1'"
}
