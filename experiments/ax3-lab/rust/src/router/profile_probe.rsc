{
:local upInspect do={
    :local c [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
    :local m [/container mounts find where list="uvpn-main" and dst="/etc/mihomo" and mode=rw]
    :local t [/system script find where name="uvpn-main-veth-change" and comment="uvpn-main: veth worker"]
    :local slot [/ip firewall address-list find where list="uvpn-main-veth-request" and address=127.0.0.1 and disabled=yes]
    :if ([:len $c]!=1 || [:len $m]!=1 || [:len $t]!=1 || [:len $slot]!=1) do={ :return "bindings" }
    :if ([:len [/container envs find where key="UVPNC_INSTALL_PROFILE"]]>0) do={ :return "profile" }
    :if ([:len [/container find where interface=uvpn-main-veth]]!=1 || [:tostr [/container get $c mountlists]]!="uvpn-main" || [:tostr [/container get $c envlists]]!="uvpn-main") do={ :return "bindings" }
    :if ([:len [/interface veth find where name="uvpn-main-veth" and comment="uvpn-main: base"]]!=1 || [:len [/interface bridge port find where bridge="uvpn-main-br" and interface="uvpn-main-veth" and comment="uvpn-main: base"]]!=1 || [:len [/user find where name="uvpn-main-panel" and group="uvpn-main-rest" and disabled=no]]!=1) do={ :return "bindings" }
    :foreach other in=[/container find] do={
        :if ($other!=[:pick $c 0]) do={
            :foreach k in=[/container get $other envlists] do={ :if ($k="uvpn-main") do={ :return "shared" } }
            :foreach k in=[/container get $other mountlists] do={ :if ($k="uvpn-main") do={ :return "shared" } }
        }
    }
    :if (!([/ip firewall address-list get $slot comment]~"^(idle\$|applied,|failed,)") || [:len [/system script job find where script="uvpn-main-veth-change"]]>0) do={ :return "busy" }
    :local vol [:tostr [/container mounts get $m src]]
    :local root [:tostr [/container get $c root-dir]]
    :local e [/container envs find where list="uvpn-main" and key="UVPNC_VETH_CIDR"]
    :local gw [/container envs find where list="uvpn-main" and key="UVPNC_VETH_GATEWAY"]
    :if ([:len $e]!=1 || [:len $gw]!=1 || [/container envs get $e value]!="@CIDR@" || [/container envs get $gw value]!="@GATEWAY@") do={ :return "bindings" }
    :if (!($vol~"^/([a-zA-Z0-9._-]+/)?universal-vpn/data(-[0-9]+)?\$")) do={ :return "volume" }
    :local base [:pick $vol 1 ([:find $vol "/data" ([:find $vol "/universal-vpn/"]+1)]+1)]
    :local marker [/file find where name=($base . "universal-vpn.install-marker")]
    :if ([:len $marker]!=1) do={ :return "marker" }
    :local release [/file get $marker contents]
    :local raw [/system script get $t source]
    :local found ($root . "|" . $vol . "|" . $release . "|" . [/container get $c image-id] . "|" . [:convert $raw from=raw to=hex transform=sha512])
    :foreach step in={"02-enable-routing.rsc";"03-disable-routing.rsc";"04-uninstall.rsc"} do={
        :local id [/file find where name=($base . $step)]
        :if ([:len $id]!=1 || [/file get $id size]>=60000) do={ :return "files" }
        :set found ($found . "|" . [:convert [/file get $id contents] from=raw to=hex transform=sha512])
    }
    :if ([:len [/file find where name=($base . "05-profile.rsc")]]!=0) do={ :return "files" }
    :local free [/system resource get free-hdd-space]
    :if ($base!="universal-vpn/") do={
        :local disk [/disk find where mount-point=[:pick $base 0 [:find $base "/"]] and mounted=yes]
        :if ([:len $disk]!=1) do={ :return "volume" }
        :set free [/disk get $disk free]
    }
    :if ($free<1048576) do={ :return "disk" }
    :return $found
}
:put [$upInspect]
}
