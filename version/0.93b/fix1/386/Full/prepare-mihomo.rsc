{
:local one [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $one]!=1 || [/container get $one image-id]!="e3d9450d953bf01b3ecb67183085e920203deed97bb36e503eb43126e69c3f06") do={:error "Expected UvpnC 0.93b 386, check architecture and Full/UPX"}
:if ([:len [/disk find where slot="uvpn-upgrade"]]>0 || [:len [/container find where "downloading/extracting"=yes]]>0) do={:error "Container task in progress"}
:local m [/container mounts find where list=[:tostr [/container get $one mountlists]] and dst="/etc/mihomo" and mode=rw]
:if ([:len $m]!=1) do={:error "No unique data mount"}
:local folder [:tostr [/container mounts get $m src]]
:if ([:pick $folder 0 1]="/") do={:set folder [:pick $folder 1 [:len $folder]]}
:local fileName ($folder . "/uvpnc-fix1-mihomo")
:if ([:len [/file find where name=$fileName and size=52203680]]!=1) do={:error ("Upload uvpnc-fix1-mihomo into " . $folder)}
:if ([/system resource get free-memory]<100663296) do={:error "Ensure at least 96 MiB of free RAM"}
:put "Check 66 MiB free on the root disk. Wait for FIX1-READY before installing."
/container shell $one cmd="/bin/sh -c 'set -eu; umask 077; d=/usr/local/lib/uvpnc-updates; r=/dev/shm/uvpnc-updates; v=/usr/local/lib/uvpnc-updates; k=mihomo; src=/etc/mihomo/uvpnc-fix1-mihomo; live=/mihomo; want=aacad2320fa184febcbfbc9a5783a7125f99e85ddd87a1c31223345dbbc666fa; old=36dae19c9a1dc5f85fa10b155e4f8f8e4fc3cdb51127d35c020e08508c69ec97; test -f \"\$src\" && test ! -L \"\$src\" || exit 10; test ! -e /run/uvpnc-update.json; test ! -e \"\$d/transaction\"; test -s /run/uvpnc-ready; test -d \"\$d\"; test ! -L \"\$d\"; test -d \"\$r\"; test ! -L \"\$r\"; test \"\$(id -u)\" = \"\$(stat -c %u \"\$v\")\"; test \"\$(stat -c %a \"\$v\")\" = 700; test -f \"\$live\"; test ! -L \"\$live\"; echo \"\$old  \$live\" | sha256sum -c -; echo \"\$want  \$src\" | sha256sum -c -; for t in \"\$r/\$k.next\" \"\$d/\$k.next\" \"\$v/\$k.fix1\" \"\$d/\$k.rescue\"; do test ! -e \"\$t\"; test ! -L \"\$t\"; test ! -e \"\$t.sha256\"; test ! -L \"\$t.sha256\"; done; echo \"29afd1fc3d172b8bac28f731f7d1ae60b0c1c1a33131e60c41da771ece7f1770  /usr/local/bin/uvpnc-lab\" | sha256sum -c -; cp \"\$src\" \"\$v/\$k.fix1\"; chmod 755 \"\$v/\$k.fix1\"; echo \"\$want  \$v/\$k.fix1\" | sha256sum -c -; printf %s \"\$want\" > \"\$v/\$k.fix1.sha256\"; chmod 600 \"\$v/\$k.fix1.sha256\"; mv -n \"\$v/\$k.fix1.sha256\" \"\$v/\$k.next.sha256\"; test ! -e \"\$v/\$k.fix1.sha256\"; mv -n \"\$v/\$k.fix1\" \"\$v/\$k.next\"; test ! -e \"\$v/\$k.fix1\"; echo \"\$want  \$v/\$k.next\" | sha256sum -c -; test \"\$(cat \"\$v/\$k.next.sha256\")\" = \"\$want\"; echo \"FIX1-READY mihomo aacad2320fa1\"; sleep 1'"
}
