{
:local one [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $one]!=1 || [/container get $one image-id]!="29032a19b652a349ed7f4c4007e6c0678c9c43fd48afbc3ab8809c737bfef192") do={:error "Expected UvpnC 0.93b armv7, check architecture and Full/UPX"}
:if ([:len [/disk find where slot="uvpn-upgrade"]]>0 || [:len [/container find where "downloading/extracting"=yes]]>0) do={:error "Container task in progress"}
:local m [/container mounts find where list=[:tostr [/container get $one mountlists]] and dst="/etc/mihomo" and mode=rw]
:if ([:len $m]!=1) do={:error "No unique data mount"}
:local folder [:tostr [/container mounts get $m src]]
:if ([:pick $folder 0 1]="/") do={:set folder [:pick $folder 1 [:len $folder]]}
:local fileName ($folder . "/uvpnc-fix1-mihomo")
:if ([:len [/file find where name=$fileName and size=51970208]]!=1) do={:error ("Upload uvpnc-fix1-mihomo into " . $folder)}
:if ([/system resource get free-memory]<100663296) do={:error "Ensure at least 96 MiB of free RAM"}
:put "Check 66 MiB free on the root disk. Wait for FIX1-READY before installing."
/container shell $one cmd="/bin/sh -c 'set -eu; umask 077; d=/usr/local/lib/uvpnc-updates; r=/dev/shm/uvpnc-updates; v=/usr/local/lib/uvpnc-updates; k=mihomo; src=/etc/mihomo/uvpnc-fix1-mihomo; live=/mihomo; want=26ebcd39a937830788562e7925574f5fac6acf04c8a33b5c992c28f4147ca0ed; old=30fa44127ded5f13fc86926822f270e2b8e554a627778a2364e3c8d57f49582e; test -f \"\$src\" && test ! -L \"\$src\" || exit 10; test ! -e /run/uvpnc-update.json; test ! -e \"\$d/transaction\"; test -s /run/uvpnc-ready; test -d \"\$d\"; test ! -L \"\$d\"; test -d \"\$r\"; test ! -L \"\$r\"; test \"\$(id -u)\" = \"\$(stat -c %u \"\$v\")\"; test \"\$(stat -c %a \"\$v\")\" = 700; test -f \"\$live\"; test ! -L \"\$live\"; echo \"\$old  \$live\" | sha256sum -c -; echo \"\$want  \$src\" | sha256sum -c -; for t in \"\$r/\$k.next\" \"\$d/\$k.next\" \"\$v/\$k.fix1\" \"\$d/\$k.rescue\"; do test ! -e \"\$t\"; test ! -L \"\$t\"; test ! -e \"\$t.sha256\"; test ! -L \"\$t.sha256\"; done; echo \"d4829e7e5d39d0ab3cc3cb698fc4411e95a2db926028bef6ba4647f09af21883  /usr/local/bin/uvpnc-lab\" | sha256sum -c -; cp \"\$src\" \"\$v/\$k.fix1\"; chmod 755 \"\$v/\$k.fix1\"; echo \"\$want  \$v/\$k.fix1\" | sha256sum -c -; printf %s \"\$want\" > \"\$v/\$k.fix1.sha256\"; chmod 600 \"\$v/\$k.fix1.sha256\"; mv -n \"\$v/\$k.fix1.sha256\" \"\$v/\$k.next.sha256\"; test ! -e \"\$v/\$k.fix1.sha256\"; mv -n \"\$v/\$k.fix1\" \"\$v/\$k.next\"; test ! -e \"\$v/\$k.fix1\"; echo \"\$want  \$v/\$k.next\" | sha256sum -c -; test \"\$(cat \"\$v/\$k.next.sha256\")\" = \"\$want\"; echo \"FIX1-READY mihomo 26ebcd39a937\"; sleep 1'"
}
