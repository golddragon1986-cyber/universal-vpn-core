{
# Universal VPN Core 0.97b. This is not an uninstaller.
:local folders {"universal-vpn"=true;"flash/universal-vpn"=true}
:foreach disk in=[/disk find where mount-filesystem=yes] do={
    :local mount [/disk get $disk mount-point]
    :if ([:len $mount] > 0) do={
        :local folder ($mount . "/universal-vpn")
        :set ($folders->$folder) true
    }
}
:local base ""
:foreach folder,present in=$folders do={
    :local fileId [/file find where name=($folder . "/universal-vpn.install-marker")]
    :if ([:len $fileId] = 1) do={
        :if ([/file get $fileId contents] != "uvpnc-0.97b") do={ :error "A different release owns this folder. Use its own scripts." }
        :if ([:len $base] > 0) do={ :error "More than one installation marker" }
        :set base $folder
    }
}
:if ([:len $base] = 0) do={ :error "Missing 0.97b marker. Check the disk before proceeding." }
:local root ($base . "/rootfs")
:local data ($base . "/data")
:local instance [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
:if ([:len $instance] = 1) do={
    :local rootPath [:tostr [/container get $instance root-dir]]
    :foreach suffix in={"-usb-a";"-usb-b"} do={
        :if ($rootPath=("/" . $base . "/rootfs" . $suffix) || $rootPath=($base . "/rootfs" . $suffix)) do={:set root ($base . "/rootfs" . $suffix)}
    }
    :if ($rootPath != $root && $rootPath != ("/" . $root)) do={ :error "Unexpected container root directory" }
    :if ([:tostr [/container get $instance mountlists]] != "uvpn-main" || [:tostr [/container get $instance envlists]] != "uvpn-main") do={ :error "Unexpected container environment or mount lists" }
}
:if ([:len $instance] != 1) do={ :error "0.97b container missing" }
:if ([:len [/ip firewall mangle find where comment~"^uvpn-main: rust clients "]] > 0 || [:len [/ip route find where comment="uvpn-main: native route"]] > 0 || [:len [/routing rule find where comment="uvpn-main: native return"]] > 0) do={
    :error "Select DIRECT and remove client overrides and exported routes in the panel before disabling routing"
}
# Read the live network as one unit. No address is provided by the caller.
:local checkVeth do={
    :local strict $1
    :local owner "uvpn-main: base"
    :local reqStatus ""
    :local req [/ip firewall address-list find where list="uvpn-main-veth-request"]
    :if ([:len $req] > 1) do={ :error "Ambiguous VETH request list" }
    :if ([:len $req] = 1) do={
        :local phase [:tostr [/ip firewall address-list get $req comment]]
        :if ([:tostr [/ip firewall address-list get $req address]] != "127.0.0.1" || [/ip firewall address-list get $req disabled] != true) do={ :error "Unexpected VETH request entry" }
        :if ($phase ~ "^(manual|pending|running),") do={ :error "VETH change in progress. Complete it or cancel the pending request." }
        :set reqStatus $phase
        :if ($phase != "idle" && !($phase ~ "^(failed|applied),.+")) do={ :error "Unexpected VETH request status" }
    }
    :local vId [/interface veth find where name="uvpn-main-veth"]
    :local bId [/interface bridge find where name="uvpn-main-br"]
    :local pId [/interface bridge port find where interface="uvpn-main-veth" or bridge="uvpn-main-br"]
    :local aId [/ip address find where interface="uvpn-main-br"]
    :local eId [/container envs find where list="uvpn-main" and key="UVPNC_VETH_CIDR"]
    :local gId [/container envs find where list="uvpn-main" and key="UVPNC_VETH_GATEWAY"]
    :if ([:len $vId] != [:len [/interface find where name="uvpn-main-veth"]] || [:len $bId] != [:len [/interface find where name="uvpn-main-br"]]) do={ :error "Unexpected VPN interface type" }
    :if ([:len $vId] > 1 || [:len $bId] > 1 || [:len $pId] > 1 || [:len $aId] > 1 || [:len $eId] > 1 || [:len $gId] > 1) do={ :error "Ambiguous VPN network or environment" }
    :if ($strict && ([:len $vId] != 1 || [:len $bId] != 1 || [:len $pId] != 1 || [:len $aId] != 1 || [:len $eId] != 1 || [:len $gId] != 1)) do={ :error "Missing VETH, bridge, bridge port, gateway or environment" }
    :if ([:len $bId] = 1) do={
        :if ([/interface bridge get $bId comment] != $owner) do={ :error "Bridge ownership changed" }
    }
    :if ([:len $pId] = 1) do={
        :if ([/interface bridge port get $pId interface] != "uvpn-main-veth" || [/interface bridge port get $pId bridge] != "uvpn-main-br" || [/interface bridge port get $pId comment] != $owner) do={ :error "Unexpected VPN bridge port" }
    }
    :local vCidr ""
    :local vGw ""
    :local vIp ""
    :local vBridge ""
    :local vNet ""
    :if ([:len $vId] = 1) do={
        :if ([/interface veth get $vId comment] != $owner) do={ :error "VETH ownership changed" }
        :local addresses [/interface veth get $vId address]
        :if ([:typeof $addresses] != "array" || [:len $addresses] != 1) do={ :error "Expected a single VETH IPv4 prefix" }
        :set vCidr [:tostr [:pick $addresses 0]]
        :set vGw [:tostr [/interface veth get $vId gateway]]
        :if ($vCidr = "" || $vGw = "") do={ :error "Incomplete VETH network" }
    }
    :if ([:len $eId] = 1) do={
        :local envCidr [:tostr [/container envs get $eId value]]
        :if ($envCidr = "" || ($vCidr != "" && $envCidr != $vCidr)) do={ :error "VETH address does not match the container environment" }
        :set vCidr $envCidr
    }
    :if ([:len $gId] = 1) do={
        :local envGw [:tostr [/container envs get $gId value]]
        :if ($envGw = "" || ($vGw != "" && $envGw != $vGw)) do={ :error "VETH gateway does not match the container environment" }
        :set vGw $envGw
    }
    :if ([:len $aId] = 1) do={
        :if ([/ip address get $aId comment] != $owner || [/ip address get $aId dynamic] = true) do={ :error "Unexpected VPN bridge address" }
        :set vBridge [:tostr [/ip address get $aId address]]
        :local bridgeGw [:pick $vBridge 0 [:find $vBridge "/"]]
        :if ($vGw != "" && $vGw != $bridgeGw) do={ :error "Bridge and VETH gateways differ" }
        :set vGw $bridgeGw
    }
    :if ($vCidr != "") do={
        :local slash [:find $vCidr "/"]
        :if ([:typeof $slash] != "num") do={ :error "Missing VETH mask" }
        :local bits [:tonum [:pick $vCidr ($slash + 1) [:len $vCidr]]]
        :set vIp [:toip [:pick $vCidr 0 $slash]]
        :if ([:typeof $vIp] != "ip" || [:typeof $bits] != "num" || $bits < 8 || $bits > 30 || $vCidr != ([:tostr $vIp] . "/" . $bits)) do={ :error "Invalid VETH prefix" }
        :if (!(($vIp in 10.0.0.0/8) || (($vIp in 172.16.0.0/12) && $bits >= 12) || (($vIp in 192.168.0.0/16) && $bits >= 16))) do={ :error "VETH must use a private subnet" }
        :local hostMask (255.255.255.255 >> $bits)
        :local netMask (255.255.255.255 ^ $hostMask)
        :set vNet ($vIp & $netMask)
        :local lastIp ($vNet | $hostMask)
        :if ($vIp = $vNet || $vIp = $lastIp) do={ :error "Invalid VETH host" }
        :if ($vGw != "") do={
            :local gatewayIp [:toip $vGw]
            :if ([:typeof $gatewayIp] != "ip" || $gatewayIp = $vIp || $gatewayIp = $vNet || $gatewayIp = $lastIp || ($gatewayIp & $netMask) != $vNet) do={ :error "Invalid VETH gateway" }
        }
        :if ([:len $aId] = 1) do={
            :if ($vBridge != ($vGw . "/" . $bits) || [:tostr [/ip address get $aId network]] != [:tostr $vNet]) do={ :error "Bridge and VETH networks differ" }
        }
    }
    :return {"host"=$vIp;"cidr"=$vCidr;"gateway"=$vGw;"bridge"=$vBridge;"network"=$vNet;"request"=$reqStatus}
}
:local checkedVeth [$checkVeth true]
:local vIp [:tostr ($checkedVeth->"host")]
:if ([:len [/container find where interface="uvpn-main-veth"]] != 1) do={ :error "A different container shares the VETH" }
:local tag "uvpn-main: routing"
# Only the three activation filters, two DNS mappings and one Fake-IP route are ours.
:if ([:len [/ip firewall nat find where comment=$tag and chain=dstnat and in-interface-list="LAN" and src-address-list="uvpn-main-lan" and action=dst-nat and (protocol=udp or protocol=tcp) and dst-port=53 and to-addresses=$vIp and to-ports=53]] != [:len [/ip firewall nat find where comment=$tag]]) do={ :error "Unrecognized routing NAT rule" }
:if ([:len [/ip firewall filter find where comment=$tag and chain=forward and ((in-interface="uvpn-main-br" and out-interface-list="LAN" and dst-address-list="uvpn-main-lan" and action=accept) or (out-interface="uvpn-main-br" and in-interface-list="LAN" and src-address-list="uvpn-main-lan" and action=accept) or (out-interface="uvpn-main-br" and dst-address="198.18.0.0/16" and action=drop))]] != [:len [/ip firewall filter find where comment=$tag]]) do={ :error "Unrecognized routing filter" }
:if ([:len [/ip route find where comment=$tag and gateway=$vIp and dst-address="198.18.0.0/16" and routing-table="main"]] != [:len [/ip route find where comment=$tag]]) do={ :error "Unrecognized Fake-IP route" }
# A partial or differently owned guard is a conflict, not an empty slot.
:local ugPresent ([:len [/tool netwatch find where name="uvpn-guard" or comment~"^uvpn-guard/"]]>0 || [:len [/ip firewall address-list find where list~"^uvpn-guard-"]]>0)
:if ([:len [/ip firewall raw find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0 || [:len [/ip firewall filter find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0 || [:len [/ip firewall nat find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0 || [:len [/ip firewall mangle find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0) do={:set ugPresent true}
:if ($ugPresent) do={
# Remove only the independent guard. This restores the original UvpnC policy.
# The standalone v1 remover checks its own hooks and chains. Also bind it to this installation.
:if ([:len $vIp]=0 || [:len [/tool netwatch find where name="uvpn-guard" or comment~"^uvpn-guard/"]]!=1 || [:len [/tool netwatch find where name="uvpn-guard" and type=dns and comment="uvpn-guard/v1" and dns-server=[:toip $vIp]]]!=1) do={:error "Unrecognized UvpnC guard or VETH. Check ownership before removal"}
:if ([:len [/ip firewall raw find where jump-target="uvpn-guard-down"]]!=1 || [:len [/ip firewall filter find where jump-target="uvpn-guard-wan"]]!=1 || [:len [/ip firewall nat find where jump-target="uvpn-guard-dns"]]!=1) do={:error "Missing or shared UvpnC guard chains"}
:local ugOwner "uvpn-guard/v1"
:local ugWatch [/tool netwatch find where name="uvpn-guard" and comment=$ugOwner and type=dns]
:if ([:len $ugWatch]!=1) do={:error "Expected one UvpnC guard Netwatch entry"}
:local ugRoute [/ip firewall mangle find where comment="uvpn-guard/v1 route" and chain=prerouting and action=accept and in-interface-list=LAN and src-address-list="uvpn-main-lan" and dst-address-list="!uvpn-guard-ok"]
:local ugDNS [/ip firewall nat find where comment="uvpn-guard/v1 dns" and chain=dstnat and action=jump and jump-target="uvpn-guard-dns" and src-address-list="uvpn-main-lan"]
:local ugBlock [/ip firewall raw find where comment="uvpn-guard/v1 raw" and chain=prerouting and action=jump and jump-target="uvpn-guard-down" and src-address-list="uvpn-main-lan"]
:local ugWAN [/ip firewall filter find where comment="uvpn-guard/v1 wan" and chain=forward and action=jump and jump-target="uvpn-guard-wan" and src-address-list="uvpn-main-lan"]
:if ([:len $ugRoute]!=1 || [:len $ugDNS]!=1 || [:len $ugBlock]!=1 || [:len $ugWAN]!=1) do={:error "Guard hooks changed. Check ownership before removal"}
:if ([:len [/ip firewall nat find where chain="uvpn-guard-dns" and comment!=$ugOwner]]>0 || [:len [/ip firewall raw find where chain="uvpn-guard-down" and comment!=$ugOwner]]>0 || [:len [/ip firewall filter find where chain="uvpn-guard-wan" and comment!=$ugOwner]]>0) do={:error "Foreign rules in the guard chains"}
/tool netwatch disable $ugWatch
:delay 4s
/ip firewall mangle remove $ugRoute
/ip firewall nat remove $ugDNS
/ip firewall raw remove $ugBlock
/ip firewall filter remove $ugWAN
/ip firewall nat remove [find where chain="uvpn-guard-dns" and comment=$ugOwner]
/ip firewall filter remove [find where chain="uvpn-guard-wan" and comment=$ugOwner]
/ip firewall raw remove [find where chain="uvpn-guard-down" and comment=$ugOwner]
/ip firewall address-list remove [find where list~"^uvpn-guard-" and comment=$ugOwner]
/ip firewall address-list remove [find where list="uvpn-guard-meta" and disabled=yes and comment~"^uvpn-guard/v1 scope "]
/ip firewall address-list remove [find where list="uvpn-guard-drive" and disabled=yes and comment~"^uvpn-guard/v1 disk,"]
/tool netwatch remove $ugWatch
:put "UvpnC guard removed. Original routing is in effect."
}
:foreach id in=[/ip firewall nat find where comment=$tag and chain=dstnat and to-addresses=$vIp and dst-port=53 and to-ports=53 and src-address-list="uvpn-main-lan"] do={ /ip firewall nat remove $id }
:foreach id in=[/ip firewall filter find where comment=$tag and chain=forward and (in-interface="uvpn-main-br" or out-interface="uvpn-main-br")] do={ /ip firewall filter remove $id }
:foreach id in=[/ip route find where comment=$tag and gateway=$vIp and dst-address="198.18.0.0/16" and routing-table="main"] do={ /ip route remove $id }
:put "Installer DNS and Fake-IP routing disabled. Refresh client DNS caches and connections."
}
