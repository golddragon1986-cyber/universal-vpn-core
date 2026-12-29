{
:local one [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $one]!=1 || [/container get $one image-id]!="b0f674fc2773ed40daedf82f393d2afcca5f7e05a8fefaf9f68ea5d6ba21623f") do={:error "Expected UvpnC 0.93b armv7-upx, check architecture and Full/UPX"}
:if ([:len [/disk find where slot="uvpn-upgrade"]]>0 || [:len [/container find where "downloading/extracting"=yes]]>0) do={:error "Container task in progress"}
:local m [/container mounts find where list=[:tostr [/container get $one mountlists]] and dst="/etc/mihomo" and mode=rw]
:if ([:len $m]!=1) do={:error "No unique data mount"}
:local folder [:tostr [/container mounts get $m src]]
:if ([:pick $folder 0 1]="/") do={:set folder [:pick $folder 1 [:len $folder]]}
:local fileName ($folder . "/uvpnc-fix1-mihomo")
:if ([:len [/file find where name=$fileName and size=11159944]]!=1) do={:error ("Upload uvpnc-fix1-mihomo into " . $folder)}
:if ([/system resource get free-memory]<100663296) do={:error "Ensure at least 96 MiB of free RAM"}
:put "Check 27 MiB free on the root disk. Wait for FIX1-READY before installing."
/container shell $one cmd="/bin/sh -c 'set -eu; umask 077; d=/usr/local/lib/uvpnc-updates; r=/dev/shm/uvpnc-updates; v=/usr/local/lib/uvpnc-updates; k=mihomo; src=/etc/mihomo/uvpnc-fix1-mihomo; live=/mihomo; want=dce6f7a61c47f286d3a6e1ff45953f0cce979312d2a5801b7f88737694e80e1f; old=e35b4d3745c33d907133e8ff17d0510ee3e5dba68011ba89e87592542c948b61; test -f \"\$src\" && test ! -L \"\$src\" || exit 10; test ! -e /run/uvpnc-update.json; test ! -e \"\$d/transaction\"; test -s /run/uvpnc-ready; test -d \"\$d\"; test ! -L \"\$d\"; test -d \"\$r\"; test ! -L \"\$r\"; test \"\$(id -u)\" = \"\$(stat -c %u \"\$v\")\"; test \"\$(stat -c %a \"\$v\")\" = 700; test -f \"\$live\"; test ! -L \"\$live\"; echo \"\$old  \$live\" | sha256sum -c -; echo \"\$want  \$src\" | sha256sum -c -; for t in \"\$r/\$k.next\" \"\$d/\$k.next\" \"\$v/\$k.fix1\" \"\$d/\$k.rescue\"; do test ! -e \"\$t\"; test ! -L \"\$t\"; test ! -e \"\$t.sha256\"; test ! -L \"\$t.sha256\"; done; echo \"10bac230c216b69c61da5c31a80a5e079f3951bfaf3ff402df17dd4bf6e20cef  /usr/local/bin/uvpnc-lab\" | sha256sum -c -; cp \"\$src\" \"\$v/\$k.fix1\"; chmod 755 \"\$v/\$k.fix1\"; echo \"\$want  \$v/\$k.fix1\" | sha256sum -c -; printf %s \"\$want\" > \"\$v/\$k.fix1.sha256\"; chmod 600 \"\$v/\$k.fix1.sha256\"; mv -n \"\$v/\$k.fix1.sha256\" \"\$v/\$k.next.sha256\"; test ! -e \"\$v/\$k.fix1.sha256\"; mv -n \"\$v/\$k.fix1\" \"\$v/\$k.next\"; test ! -e \"\$v/\$k.fix1\"; echo \"\$want  \$v/\$k.next\" | sha256sum -c -; test \"\$(cat \"\$v/\$k.next.sha256\")\" = \"\$want\"; echo \"FIX1-READY mihomo dce6f7a61c47\"; sleep 1'"
}
