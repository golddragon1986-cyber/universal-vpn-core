{
# Universal VPN Core 0.971b only. This permanently deletes the mounted data.
# Set the one-use confirmation in the same terminal before importing.
:global uvpnRemove0971
:if ($uvpnRemove0971 != "DELETE-0.971b") do={ :error "Back up first. Set :global uvpnRemove0971 \"DELETE-0.971b\" before importing this file" }
:set uvpnRemove0971
:local pfValid do={
    :if ([:typeof $1]!="array" || [:len $1]!=7) do={ :error "Invalid installation profile" }
    :foreach n in=$1 do={
        :local text [:tostr $n]
        :if ([:len $text]>31 || !($text~"^[a-zA-Z][a-zA-Z0-9._-]*\$") || ($text~"^(uvpn-guard-|uvpn-rc-)") || ($text~"^(none|all|true|false|yes|no|uvpn-main-management|uvpn-main-veth-request|uvpn-check-ram|uvpn-previous|uvpn-upgrade)\$")) do={ :error "Invalid name. Start with a letter, use 1-31 letters, digits, dot, dash or underscore" }
    }
    :if (($1->1)=($1->2) || [:convert ($1->6) transform=lc]="admin") do={ :error "Check bridge, VETH or REST username" }
    :return true
}
:local pfRow [/container envs find where key="UVPNC_INSTALL_PROFILE"]
:if ([:len $pfRow]!=1) do={ :error "Missing or ambiguous UvpnC installation profile" }
:local pfRaw [:tostr [/container envs get $pfRow value]]
:local pf [:toarray $pfRaw]
:local pfChecked [$pfValid $pf]
:local clients ($pf->5)
:if ([:serialize value=$pf to=dsv delimiter=","]!=$pfRaw || [/container envs get $pfRow list]!=($pf->4)) do={ :error "UvpnC installation profile changed" }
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
        :if ([/file get $fileId contents] != "uvpnc-0.971b") do={ :error "A different release owns this folder. Use its own scripts." }
        :if ([:len $base] > 0) do={ :error "More than one installation marker" }
        :set base $folder
    }
}
:if ([:len $base] = 0) do={ :error "Missing 0.971b marker. Check the disk before proceeding." }
:local root ($base . "/rootfs")
:local data ($base . "/data")
:local previousLayers [:toarray ""]
:local privateLayers ("/" . $base . "/layers")
:local instance [/container find where name=($pf->0) and interface=($pf->1)]
:if ([:len $instance] = 1) do={
    :local rootPath [:tostr [/container get $instance root-dir]]
    :foreach suffix in={"-usb-a";"-usb-b"} do={
        :if ($rootPath=("/" . $base . "/rootfs" . $suffix) || $rootPath=($base . "/rootfs" . $suffix)) do={:set root ($base . "/rootfs" . $suffix)}
    }
    :if ([:tostr [/container get $instance layer-dir]]=$privateLayers) do={
        :set previousLayers [/container get $instance layers]
    }
    :if ($rootPath != $root && $rootPath != ("/" . $root)) do={ :error "Unexpected container root directory" }
    :if ([:tostr [/container get $instance mountlists]] != ($pf->3) || [:tostr [/container get $instance envlists]] != ($pf->4)) do={ :error "Unexpected container environment or mount lists" }
}
:local tagBase "uvpn-main: base"
:local rustTag "^uvpn-main: rust clients [0-9a-f]+:[0-9]+\$"
# Verify ownership and shared resources before interrupting service.
:if ([:len $instance] > 1 || [:len [/container find where name=($pf->0)]] != [:len $instance]) do={ :error "Unexpected container identity" }
:foreach id in=[/container find] do={
    :if ([/container get $id name] != ($pf->0)) do={
        :if ([/container get $id interface] = ($pf->1)) do={ :error "Another container uses the interface" }
        :local otherRoot [:tostr [/container get $id root-dir]]
        :if ([:pick $otherRoot 0 1] = "/") do={ :set otherRoot [:pick $otherRoot 1 [:len $otherRoot]] }
        :if ($otherRoot = $base || [:pick $otherRoot 0 ([:len $base] + 1)] = ($base . "/")) do={ :error "Another container uses the installation folder" }
        :foreach group in=[/container get $id mountlists] do={ :if ($group = ($pf->3)) do={ :error "Another container uses the mount list" } }
        :foreach group in=[/container get $id envlists] do={ :if ($group = ($pf->4)) do={ :error "Another container uses the environment list" } }
    }
}
:foreach id in=[/container mounts find] do={
    :local sourcePath [:tostr [/container mounts get $id src]]
    :if ([:pick $sourcePath 0 1] = "/") do={ :set sourcePath [:pick $sourcePath 1 [:len $sourcePath]] }
    :if ([/container mounts get $id list] = ($pf->3)) do={
        :if ($sourcePath != $data || [/container mounts get $id dst] != "/etc/mihomo") do={ :error "Unexpected VPN mount" }
    } else={
        :if ($sourcePath = $base || [:pick $sourcePath 0 ([:len $base] + 1)] = ($base . "/")) do={ :error "Other mount uses VPN storage" }
    }
}
:if ([:len $instance] = 1 && [:len [/container mounts find where list=($pf->3)]] != 1) do={ :error "Missing or ambiguous VPN data mount" }
:foreach id in=[/container envs find where list=($pf->4)] do={
    :local envKey [/container envs get $id key]
    :if ($envKey != "MIHOMO_ROUTEROS_REST_PASSWORD" && $envKey != "MIHOMO_ROUTEROS_REST_CA" && $envKey != "UVPNC_VETH_CIDR" && $envKey != "UVPNC_VETH_GATEWAY" && $envKey != "UVPNC_INSTALL_PROFILE" && $envKey != "UVPNC_WWW_SSL_SHA512") do={ :error "Unexpected keys in the environment list" }
    :if ([:len [/container envs find where list=($pf->4) and key=$envKey]] != 1) do={ :error "Ambiguous container environment key" }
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
    :local vId [/interface veth find where name=($pf->1)]
    :local bId [/interface bridge find where name=($pf->2)]
    :local pId [/interface bridge port find where interface=($pf->1) or bridge=($pf->2)]
    :local aId [/ip address find where interface=($pf->2)]
    :local eId [/container envs find where list=($pf->4) and key="UVPNC_VETH_CIDR"]
    :local gId [/container envs find where list=($pf->4) and key="UVPNC_VETH_GATEWAY"]
    :if ([:len $vId] != [:len [/interface find where name=($pf->1)]] || [:len $bId] != [:len [/interface find where name=($pf->2)]]) do={ :error "Unexpected VPN interface type" }
    :if ([:len $vId] > 1 || [:len $bId] > 1 || [:len $pId] > 1 || [:len $aId] > 1 || [:len $eId] > 1 || [:len $gId] > 1) do={ :error "Ambiguous VPN network or environment" }
    :if ($strict && ([:len $vId] != 1 || [:len $bId] != 1 || [:len $pId] != 1 || [:len $aId] != 1 || [:len $eId] != 1 || [:len $gId] != 1)) do={ :error "Missing VETH, bridge, bridge port, gateway or environment" }
    :if ([:len $bId] = 1) do={
        :if ([/interface bridge get $bId comment] != $owner) do={ :error "Bridge ownership changed" }
    }
    :if ([:len $pId] = 1) do={
        :if ([/interface bridge port get $pId interface] != ($pf->1) || [/interface bridge port get $pId bridge] != ($pf->2) || [/interface bridge port get $pId comment] != $owner) do={ :error "Unexpected VPN bridge port" }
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
:local strictVeth ([:len $instance] = 1)
:local checkedVeth [$checkVeth $strictVeth pf=$pf]
:local vIp [:tostr ($checkedVeth->"host")]
:local vBridge ($checkedVeth->"bridge")
:local vSrc ""
:if ([:len $vIp] > 0) do={ :set vSrc ($vIp . "/32") }
:local worker "uvpn-main-veth-change"
:local workerTag "uvpn-main: veth worker"
:local tasks [/system scheduler find where name=$worker]
:local scripts [/system script find where name=$worker]
:if ([:len $tasks] > 1 || [:len $scripts] > 1) do={ :error "Ambiguous VETH worker" }
:foreach id in=$tasks do={
    :if ([/system scheduler get $id comment] != $workerTag) do={ :error "VETH scheduler ownership changed" }
}
:foreach id in=$scripts do={
    :if ([/system script get $id comment] != $workerTag) do={ :error "VETH worker ownership changed" }
}
:foreach id in=[/certificate find where name="uvpn-main-rest"] do={
    :if ([/certificate get $id common-name] != "uvpn-main-router.invalid") do={ :error "REST certificate ownership changed" }
}
:foreach id in=[/certificate find where name="uvpn-main-ca"] do={
    :if ([/certificate get $id common-name] != "UvpnC-Local-CA") do={ :error "VPN CA ownership changed" }
}
:local tag "uvpn-main: routing"
:if ([:len $vIp] = 0) do={
    :if ([:len [/ip route find where comment="uvpn-main: native route" or comment=$tag]] > 0 || [:len [/routing rule find where comment="uvpn-main: native return"]] > 0 || [:len [/ip firewall nat find where comment=$tag]] > 0 || [:len [/ip firewall filter find where comment=$tag]] > 0) do={ :error "Cannot verify active rules without the installed VETH address" }
} else={
    :if ([:len [/ip route find where comment="uvpn-main: native route"]] != [:len [/ip route find where comment="uvpn-main: native route" and gateway=$vIp and routing-table="main"]]) do={ :error "Unexpected native route owner" }
    :if ([:len [/routing rule find where comment="uvpn-main: native return"]] != [:len [/routing rule find where table="uvpn-main-direct" and comment="uvpn-main: native return" and src-address=$vSrc]]) do={ :error "Unexpected native return owner" }
    # Only the three activation filters, two DNS mappings and one Fake-IP route are ours.
    :if ([:len [/ip firewall nat find where comment=$tag and chain=dstnat and in-interface-list="LAN" and src-address-list=($pf->5) and action=dst-nat and (protocol=udp or protocol=tcp) and dst-port=53 and to-addresses=$vIp and to-ports=53]] != [:len [/ip firewall nat find where comment=$tag]]) do={ :error "Unrecognized routing NAT rule" }
    :if ([:len [/ip firewall filter find where comment=$tag and chain=forward and ((in-interface=($pf->2) and out-interface-list="LAN" and dst-address-list=($pf->5) and action=accept) or (out-interface=($pf->2) and in-interface-list="LAN" and src-address-list=($pf->5) and action=accept) or (out-interface=($pf->2) and dst-address="198.18.0.0/16" and action=drop))]] != [:len [/ip firewall filter find where comment=$tag]]) do={ :error "Unrecognized routing filter" }
    :if ([:len [/ip route find where comment=$tag and gateway=$vIp and dst-address="198.18.0.0/16" and routing-table="main"]] != [:len [/ip route find where comment=$tag]]) do={ :error "Unrecognized Fake-IP route" }
}
# Validate both halves before stopping anything. No saved ACL is normal
# for earlier installs and for services whose address list was empty.
:local aclFile [/file find where name=($base . "/www-ssl-before.json")]
:local aclKey [/container envs find where list=($pf->4) and key="UVPNC_WWW_SSL_SHA512"]
:local restoreFrom ""
:if ([:len $aclKey] > 0 || [:len $aclFile] > 0) do={
    :if ([:len $aclKey] != 1 || [:len $aclFile] != 1) do={ :error "Incomplete www-ssl backup. No changes made." }
    :local aclJson [/file get $aclFile contents]
    :if ([:convert $aclJson from=raw to=hex transform=sha512] != [/container envs get $aclKey value]) do={ :error "www-ssl backup checksum mismatch. No changes made." }
    :set restoreFrom [:deserialize value=$aclJson from=json options=json.no-string-conversion]
    :if ([:typeof $restoreFrom] != "array" || [:len $restoreFrom] = 0) do={ :error "Invalid www-ssl backup. No changes made." }
    :if ([:len [/ip service find where name="www-ssl" and dynamic=no and certificate="uvpn-main-rest"]] != 1) do={ :error "REST service ownership changed. Backup retained." }
}
# Do not reset a service subsequently assigned to other administrators.
:foreach id in=[/ip service find where name="www-ssl" and dynamic=no and certificate="uvpn-main-rest"] do={
    :local allowed [:tostr [/ip service get $id available-from]]
    :if ([/ip service get $id port] != 8443 || [:len $vIp] = 0 || ($allowed != $vSrc && $allowed != $vIp)) do={ :error "REST service ownership changed" }
}
:foreach id in=[/routing table find where (name~"^uvpn-rc-" and comment~$rustTag) or (name="uvpn-main-direct" and comment=$tagBase)] do={
    :local rtName [/routing table get $id name]
    :foreach routeId in=[/ip route find where routing-table=$rtName] do={
        :local routeComment [/ip route get $routeId comment]
        :if ($rtName = "uvpn-main-direct") do={
            :if ($routeComment != "uvpn-main: WAN bypass") do={ :error "Another route uses the WAN bypass table" }
        } else={
            :if (!($routeComment ~ $rustTag)) do={ :error "Another route uses a VPN table" }
        }
    }
    :foreach ruleId in=[/routing rule find where table=$rtName] do={
        :if ([/routing rule get $ruleId comment] != "uvpn-main: native return") do={ :error "Another routing rule uses a VPN table" }
    }
    :foreach ruleId in=[/ip firewall mangle find where action=mark-routing and new-routing-mark=$rtName] do={
        :if (!([/ip firewall mangle get $ruleId comment] ~ $rustTag)) do={ :error "Another mangle rule uses a VPN table" }
    }
}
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
:local ugRoute [/ip firewall mangle find where comment="uvpn-guard/v1 route" and chain=prerouting and action=accept and in-interface-list=LAN and src-address-list=($pf->5) and dst-address-list="!uvpn-guard-ok"]
:local ugDNS [/ip firewall nat find where comment="uvpn-guard/v1 dns" and chain=dstnat and action=jump and jump-target="uvpn-guard-dns" and src-address-list=($pf->5)]
:local ugBlock [/ip firewall raw find where comment="uvpn-guard/v1 raw" and chain=prerouting and action=jump and jump-target="uvpn-guard-down" and src-address-list=($pf->5)]
:local ugWAN [/ip firewall filter find where comment="uvpn-guard/v1 wan" and chain=forward and action=jump and jump-target="uvpn-guard-wan" and src-address-list=($pf->5)]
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
:if ([:len $instance] = 1) do={
    :if ([/container get $instance running] = true) do={ /container stop $instance }
    :local deadline ([/system resource get uptime] + 2m)
    :while ([/container get $instance stopped] != true) do={
        :if ([/system resource get uptime] >= $deadline) do={ :error "Container is not stopped. Check status and retry." }
        :delay 1s
    }
}
# The container can no longer submit requests. Re-read all live bindings before deletion.
:local checkedAgain [$checkVeth $strictVeth pf=$pf]
:if (($checkedAgain->"cidr") != ($checkedVeth->"cidr") || ($checkedAgain->"gateway") != ($checkedVeth->"gateway")) do={ :error "VETH changed while stopping the container" }
:if ([:len $instance] = 1) do={
    :if ([/container get $instance start-on-boot] = true) do={ /container set $instance start-on-boot=no }
}
:foreach id in=[/system scheduler find where name=$worker and comment=$workerTag] do={ /system scheduler remove $id }
:foreach id in=[/system script find where name=$worker and comment=$workerTag] do={ /system script remove $id }
:local reqStatus ($checkedAgain->"request")
:if ([:len $reqStatus] > 0) do={
    :foreach id in=[/ip firewall address-list find where list="uvpn-main-veth-request" and address="127.0.0.1" and disabled=yes and comment=$reqStatus] do={ /ip firewall address-list remove $id }
}
:if ([:len $vIp] > 0) do={
    :foreach id in=[/ip firewall nat find where comment=$tag and chain=dstnat and to-addresses=$vIp and dst-port=53 and to-ports=53 and src-address-list=($pf->5)] do={ /ip firewall nat remove $id }
    :foreach id in=[/ip firewall filter find where comment=$tag and chain=forward and (in-interface=($pf->2) or out-interface=($pf->2))] do={ /ip firewall filter remove $id }
    :foreach id in=[/ip route find where comment=$tag and gateway=$vIp and dst-address="198.18.0.0/16" and routing-table="main"] do={ /ip route remove $id }
}
# Detach scenario/client ingress before deleting chains, routes and tables.
:foreach id in=[/ip firewall mangle find where comment~$rustTag and action=jump and jump-target~"^uvpn-rc-"] do={ /ip firewall mangle remove $id }
:foreach id in=[/ip firewall mangle find where comment~$rustTag and chain~"^uvpn-rc-"] do={ /ip firewall mangle remove $id }
:foreach id in=[/ip firewall nat find where comment~$rustTag and chain=dstnat and src-address-list~"^uvpn-rc-"] do={ /ip firewall nat remove $id }
:foreach id in=[/ip firewall filter find where comment~$rustTag and chain=forward] do={ /ip firewall filter remove $id }
:foreach id in=[/ip firewall address-list find where comment~$rustTag and list~"^uvpn-rc-"] do={ /ip firewall address-list remove $id }
:foreach id in=[/ip route find where comment~$rustTag and routing-table~"^uvpn-rc-"] do={ /ip route remove $id }
:foreach id in=[/routing table find where name~"^uvpn-rc-" and comment~$rustTag] do={ /routing table remove $id }
:if ([:len $vIp] > 0) do={ :foreach id in=[/ip route find where comment="uvpn-main: native route" and gateway=$vIp and routing-table="main"] do={ /ip route remove $id } }
:if ([:len [/routing table find where name="uvpn-main-direct" and comment=$tagBase]] = 1) do={
    :if ([:len $vIp] > 0) do={
        :foreach id in=[/routing rule find where table="uvpn-main-direct" and comment="uvpn-main: native return" and src-address=$vSrc] do={ /routing rule remove $id }
    }
    :foreach id in=[/ip route find where routing-table="uvpn-main-direct" and comment="uvpn-main: WAN bypass" and dst-address="0.0.0.0/0"] do={ /ip route remove $id }
    :if ([:len [/routing rule find where table="uvpn-main-direct"]] = 0 && [:len [/ip route find where routing-table="uvpn-main-direct"]] = 0) do={
        /routing table remove [find where name="uvpn-main-direct" and comment=$tagBase]
    }
}
# Release only DHCP leases made static by this installation.
:foreach leaseId in=[/ip dhcp-server lease find where dynamic=no and (comment="uvpn-main: dhcp-pin" or comment~"^uvpn-main: dhcp-pin [|] ")] do={ /ip dhcp-server lease remove $leaseId }
:if ([:len $instance] = 1) do={
    /container remove $instance
    :local deadline ([/system resource get uptime] + 2m)
    :while ([:len [/container find where name=($pf->0)]] > 0) do={
        :if ([/system resource get uptime] >= $deadline) do={ :error "Container removal pending; retry after it completes" }
        :delay 1s
    }
}
:foreach id in=[/container mounts find where list=($pf->3)] do={ /container mounts remove $id }
# Close REST before removing the input filter.
:foreach id in=[/ip service find where name="www-ssl" and dynamic=no and certificate="uvpn-main-rest"] do={
    /ip service set $id disabled=yes port=443 certificate=none available-from=$restoreFrom
    :if ([:tostr [/ip service get $id available-from]] != [:tostr $restoreFrom]) do={ :error "Check www-ssl recovery. Backup retained." }
}
:if ([:len $aclFile] = 1) do={ /file remove $aclFile }
:foreach id in=[/container envs find where list=($pf->4)] do={ /container envs remove $id }
:foreach id in=[/user find where name=($pf->6) and group="uvpn-main-rest"] do={ /user remove $id }
:if ([:len [/user find where group="uvpn-main-rest"]] = 0) do={
    :foreach id in=[/user group find where name="uvpn-main-rest"] do={ /user group remove $id }
}
:foreach id in=[/certificate find where name="uvpn-main-rest" and common-name="uvpn-main-router.invalid"] do={ /certificate remove $id }
:foreach id in=[/certificate find where name="uvpn-main-ca" and common-name="UvpnC-Local-CA"] do={ /certificate remove $id }
:foreach id in=[/ip firewall nat find where comment=$tagBase and ((chain=dstnat and protocol=tcp and dst-port=19091 and action=dst-nat and to-ports=9091) or (chain=srcnat and out-interface-list="WAN" and action=masquerade))] do={ /ip firewall nat remove $id }
:foreach id in=[/ip firewall filter find where comment=$tagBase and ((chain=forward and action=jump and jump-target="uvpn-main-in") or chain="uvpn-main-in" or (chain=input and (in-interface=($pf->2) or (protocol=tcp and dst-port=8443 and action=drop))))] do={ /ip firewall filter remove $id }
:foreach id in=[/ip firewall address-list find where list=($pf->5) and (comment=$tagBase or comment~"^uvpn-main: client [0-9a-f]+ [|] " or comment="uvpn-main: clients list marker")] do={ /ip firewall address-list remove $id }
:foreach id in=[/ip firewall address-list find where list="uvpn-main-management" and comment~"^uvpn-main: management [0-9a-f]+ [0-9]+\$"] do={ /ip firewall address-list remove $id }
:if ([:len $vBridge] > 0) do={ :foreach id in=[/ip address find where interface=($pf->2) and address=$vBridge and comment=$tagBase] do={ /ip address remove $id } }
:foreach id in=[/interface bridge port find where bridge=($pf->2) and interface=($pf->1) and comment=$tagBase] do={ /interface bridge port remove $id }
:foreach id in=[/interface bridge find where name=($pf->2) and comment=$tagBase] do={ /interface bridge remove $id }
:foreach id in=[/interface veth find where name=($pf->1) and comment=$tagBase] do={ /interface veth remove $id }
# Only this marker authorizes deletion, never a similarly named directory.
:local marker ($base . "/universal-vpn.install-marker")
:if ([/file get [find where name=$marker] contents] != "uvpnc-0.971b") do={ :error "Installation marker changed" }
:foreach id in=[/file find where (name=$root or name=$data) and (type="directory" or type="container store")] do={ /file remove $id }
:if ([:len [/file find where name=$root or name=$data]] > 0) do={ :error ("Working files remain in " . $base) }
# Only the old service's exact lower layers, never the directory itself.
:if ([:tostr [/container config get layer-dir]]!=$privateLayers) do={
    :foreach key in=$previousLayers do={
        :if ([:len $key]=64 && $key~"^[a-f0-9]+\$") do={
            :local path ($base . "/layers/" . $key)
            :local safe true
            :foreach c in=[/container find] do={
                :if ([/container get $c "downloading/extracting"]=true || [:tostr [/container get $c layer-dir]]=$privateLayers) do={:set safe false}
            }
            :foreach m in=[/container mounts find] do={
                :local src [:tostr [/container mounts get $m src]]
                :if ($src=$privateLayers || [:pick $src 0 ([:len $privateLayers]+1)]=($privateLayers . "/")) do={:set safe false}
            }
            :local orphan [/file find where name=$path and type="container store"]
            :if ($safe && [:len $orphan]=1 && [:len [/container layers find where name=$key and layer-dir=$privateLayers]]=0) do={/file remove $orphan}
        }
    }
}
/file remove [find where name=$marker]
:put ("Universal VPN Core 0.971b removed, including user data. Release files retained in " . $base)
}
