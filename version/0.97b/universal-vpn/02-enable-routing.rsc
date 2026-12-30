{
# Universal VPN Core 0.97b. Enable routing only after readiness checks.
:if ([/system device-mode get fetch] != true) do={ :error "Readiness checks require fetch=yes in device-mode" }
:local lan "LAN"
:local clients "uvpn-main-lan"
:local tag "uvpn-main: routing"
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
:if ([:len $instance] != 1) do={ :error "Unified container not installed" }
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
:if ([:len [/interface list find where name=$lan]] != 1) do={ :error "LAN interface list missing" }
:if ([:len [/ip route find where dst-address="198.18.0.0/16"]] > 0 || [:len [/ip firewall nat find where comment=$tag]] > 0 || [:len [/ip firewall filter find where comment=$tag]] > 0) do={ :error "Existing Fake-IP route or activation rules" }
:if ([:len [/ip firewall address-list find where list=$clients]] = 0) do={ :error "Client address list missing; install or migrate the LAN ACL first" }
:put "Waiting for the Rust panel and Mihomo..."
:local panelReady false
:local deadline ([/system resource get uptime] + 5m)
:while (!$panelReady && [/system resource get uptime] < $deadline) do={
    :delay 2s
    :do {
        :local probe [/tool fetch url=("http://" . $vIp . ":9091/api/lab/status") output=user as-value idle-timeout=5s]
        :local response [:deserialize ($probe->"data") from=json]
        :if (($response->"status") = "ready" && ($response->"panel") = "rust" && ($response->"standalone") = true && ($response->"mihomo_count") = 1) do={ :set panelReady true }
    } on-error={}
}
:if (!$panelReady) do={ :error "The native panel and one Mihomo did not become ready; routing was not enabled" }
:put ("Checking DNS at " . $vIp . "...")
:local dnsReady false
:local dnsDeadline ([/system resource get uptime] + 1m)
:while (!$dnsReady && [/system resource get uptime] < $dnsDeadline) do={
    :do {
        :local answer [:resolve domain-name="example.com" server=[:toip $vIp] type=ipv4]
        :if ([:typeof $answer] = "ip") do={ :set dnsReady true }
    } on-error={}
    :if (!$dnsReady) do={ :delay 2s }
}
:if (!$dnsReady) do={ :error "Container DNS did not answer; routing was not enabled" }
# Recheck after the readiness wait, which may overlap a network change.
:local checkedAgain [$checkVeth true]
:if (($checkedAgain->"cidr") != ($checkedVeth->"cidr") || ($checkedAgain->"gateway") != ($checkedVeth->"gateway")) do={ :error "VETH changed while waiting for readiness" }
:if ([:len [/ip route find where dst-address="198.18.0.0/16" or comment=$tag]] > 0 || [:len [/ip firewall nat find where comment=$tag]] > 0 || [:len [/ip firewall filter find where comment=$tag]] > 0) do={ :error "Activation rules changed while waiting" }
:local firstFilter [:pick [/ip firewall filter find where dynamic=no] 0]
:local firstNat [:pick [/ip firewall nat find where dynamic=no] 0]
# A partial or differently owned guard is a conflict, not an empty slot.
:local ugPresent ([:len [/tool netwatch find where name="uvpn-guard" or comment~"^uvpn-guard/"]]>0 || [:len [/ip firewall address-list find where list~"^uvpn-guard-"]]>0)
:if ([:len [/ip firewall raw find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0 || [:len [/ip firewall filter find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0 || [:len [/ip firewall nat find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0 || [:len [/ip firewall mangle find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0) do={:set ugPresent true}
# Fail-open uses the existing LAN resolver. Never change global DNS or the WAN firewall.
:if ($ugPresent) do={:error "Existing UvpnC guard or conflicting rules. Check ownership before installing"}
:if ([:len [/interface list member find where list="WAN" and disabled=no]]=0) do={:error "UvpnC guard requires an active WAN list member"}
:if (![/ip dns get allow-remote-requests]) do={:error "UvpnC guard needs RouterOS DNS for LAN clients. Restrict DNS to LAN before enabling allow-remote-requests"}
:foreach ugKind in={"servers";"dynamic-servers";"use-doh-server"} do={
    :foreach ugServer in=[/ip dns get $ugKind] do={
        :local ugAddr [:tostr $ugServer]
        :if ([:pick $ugAddr 0 8]="https://") do={:set ugAddr [:pick $ugAddr 8 [:len $ugAddr]]}
        :foreach ugSep in={"@";"/";":"} do={:set ugAddr [:pick $ugAddr 0 [:find ($ugAddr . $ugSep) $ugSep]]}
        :if ($ugAddr=[:tostr $vIp]) do={:error "RouterOS DNS must not use the UvpnC container"}
    }
}
:do {
    :local ugReal [:resolve domain-name="example.org" type=ipv4]
    :if ([:typeof $ugReal]!="ip" || $ugReal in 198.18.0.0/15) do={:error "Invalid DNS answer"}
} on-error={:error "UvpnC guard requires an independent RouterOS resolver with a real IPv4 answer for example.org"}
:onerror ugActivation in={
    /ip route add dst-address=198.18.0.0/16 gateway=$vIp comment=$tag
    /ip firewall filter add chain=forward in-interface-list=$lan src-address-list=$clients out-interface=uvpn-main-br dst-address=("!" . $vIp) action=accept comment=$tag
    /ip firewall filter add chain=forward in-interface=uvpn-main-br dst-address-list=$clients out-interface-list=$lan connection-state=established,related action=accept comment=$tag
    /ip firewall filter add chain=forward dst-address=198.18.0.0/16 out-interface=uvpn-main-br action=drop comment=$tag
    :if ([:typeof $firstFilter] = "id") do={
        :foreach id in=[/ip firewall filter find where comment=$tag] do={ /ip firewall filter move $id destination=$firstFilter }
    }
    /ip firewall nat add chain=dstnat in-interface-list=$lan src-address-list=$clients protocol=udp dst-port=53 action=dst-nat to-addresses=$vIp to-ports=53 comment=$tag
    /ip firewall nat add chain=dstnat in-interface-list=$lan src-address-list=$clients protocol=tcp dst-port=53 action=dst-nat to-addresses=$vIp to-ports=53 comment=$tag
    :if ([:typeof $firstNat] = "id") do={
        :foreach id in=[/ip firewall nat find where comment=$tag] do={ /ip firewall nat move $id destination=$firstNat }
    }
# UvpnC IPv4 guard v1. Run from an administrator terminal, after routing is enabled.
:local ugMode "open"
:local ugLocks ""
:local ugDNS "router"
:local ugTest "example.org"
:local ugOwner "uvpn-guard/v1"
:local ugPolicyOnly false
:if ($ugMode!="open" && $ugMode!="closed" && $ugMode!="individual") do={:error "Unknown policy"}
:local ugSources [:toarray ""]
:if ($ugMode="closed") do={:set ugSources [:toarray "0.0.0.0/0"]}
:if ($ugMode="individual") do={
    :if ([:len $ugLocks]=0 || [:len $ugLocks]>4096) do={:error "Specify client IPv4 addresses or prefixes"}
    :set ugSources [:toarray $ugLocks]
    :if ([:len $ugSources]>128) do={:error "Maximum 128 protected prefixes"}
    :foreach ugItem in=$ugSources do={
        :local ugText [:tostr $ugItem]
        :local ugSlash [:find $ugText "/"]
        :local ugIP [:toip $ugText]
        :if ([:typeof $ugSlash]="num") do={:set ugIP [:toip [:pick $ugText 0 $ugSlash]]}
        :if ([:typeof $ugIP]!="ip" || !(($ugIP in 10.0.0.0/8) || ($ugIP in 172.16.0.0/12) || ($ugIP in 192.168.0.0/16))) do={:error "Private LAN clients only"}
        :if ([:typeof $ugSlash]="num") do={
            :local ugWidth [:tonum [:pick $ugText ($ugSlash+1) [:len $ugText]]]
            :if ([:typeof $ugWidth]!="num" || $ugWidth<24 || $ugWidth>32 || $ugText!=([:tostr $ugIP]."/".[:tostr $ugWidth])) do={:error "Use /24 to /32 for client networks"}
        } else={:if ($ugText!=[:tostr $ugIP]) do={:error "Invalid client address"}}
    }
}
:if (!$ugPolicyOnly) do={
    :if ([:len [/tool netwatch find where name="uvpn-guard"]]>0 || [:len [/ip firewall address-list find where list~"^uvpn-guard-"]]>0) do={:error "Guard already present. Check its owner before changing it"}
    :if ([:len [/ip firewall raw find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0 || [:len [/ip firewall filter find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0 || [:len [/ip firewall nat find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0 || [:len [/ip firewall mangle find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0) do={:error "Guard rule namespace in use"}
} else={
    :if ([:len [/tool netwatch find where name="uvpn-guard" and comment=$ugOwner and type=dns and !disabled]]!=1 || [:len [/ip firewall address-list find where list="uvpn-guard-lock" and comment!=$ugOwner]]>0) do={:error "Missing guard or foreign lock entry"}
    :local ugSaved [/ip firewall nat find where chain="uvpn-guard-dns" and comment=$ugOwner and protocol=udp and dst-port=53]
    :if ([:len $ugSaved]!=1) do={:error "Unknown DNS rule"}
    :set ugDNS "router"
    :if ([/ip firewall nat get $ugSaved action]="dst-nat") do={:set ugDNS [:tostr [/ip firewall nat get $ugSaved to-addresses]]}
}
:if (![/system device-mode get fetch]) do={:error "RouterOS fetch is disabled"}
:local ugV [/interface veth find where name="uvpn-main-veth"]
:if ([:len $ugV]!=1 || [:len [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]]!=1) do={:error "Missing UvpnC container"}
:if (!$ugPolicyOnly && [:len [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]]!=1) do={:error "Expected a running UvpnC container"}
:local ugAddr [:tostr [/interface veth get $ugV address]]
:local ugHost [:toip [:pick $ugAddr 0 [:find $ugAddr "/"]]]
:local ugGateway [:toip [/interface veth get $ugV gateway]]
:if ([:typeof $ugHost]!="ip" || [:typeof $ugGateway]!="ip") do={:error "Check UvpnC IPv4 addresses"}
:if ([:len [/ip firewall address-list find where list="uvpn-main-lan" and disabled=no]]=0 || [:len [/interface list member find where list="LAN" and disabled=no]]=0 || [:len [/interface list member find where list="WAN" and disabled=no]]=0) do={:error "Check LAN, WAN and uvpn-main-lan"}
:if ([:len [/ip firewall nat find where chain="dstnat" and action="dst-nat" and src-address-list="uvpn-main-lan" and to-addresses=[:tostr $ugHost] and dst-port=53 and !disabled]]<2) do={:error "Enable UvpnC DNS routing first"}
:if ($ugMode!="open" && [:len [/ipv6 route find where dst-address="::/0" and active=yes]]>0) do={:error "Protect IPv6 separately before using strict IPv4 policy"}
:if ($ugDNS="router") do={
        :if (![/ip dns get allow-remote-requests]) do={:error "Specify an independent IPv4 DNS or configure the LAN router resolver"}
        :foreach ugServer in=([/ip dns get servers],[/ip dns get dynamic-servers]) do={
            :if ([:tostr $ugServer]=[:tostr $ugHost]) do={:error "Router DNS uses the container"}
        }
        :local ugReal [:resolve domain-name=$ugTest type=ipv4]
        :if ([:typeof $ugReal]!="ip" || $ugReal in 198.18.0.0/15) do={:error "Router DNS needs a real IPv4 answer"}
    } else={
        :local ugResolver [:toip $ugDNS]
        :if ([:typeof $ugResolver]!="ip" || $ugResolver=$ugHost || $ugResolver in 198.18.0.0/15 || $ugResolver in 127.0.0.0/8 || $ugResolver in 224.0.0.0/3 || $ugResolver in 0.0.0.0/8) do={:error "Invalid fallback DNS"}
        :local ugReal [:resolve domain-name=$ugTest server=$ugResolver type=ipv4]
        :if ([:typeof $ugReal]!="ip" || $ugReal in 198.18.0.0/15) do={:error "Fallback DNS needs a real IPv4 answer"}
    }
# Add protections before retiring old ones. Repeating the same policy is a no-op.
:if ($ugPolicyOnly) do={
    :local ugOld [/ip firewall address-list find where list="uvpn-guard-lock" and comment=$ugOwner]
    :local ugKeep [:toarray ""]
    :foreach ugItem in=$ugSources do={
        :local ugValue [:tostr $ugItem]
        :if ([:pick $ugValue ([:len $ugValue]-3) [:len $ugValue]]="/32") do={:set ugValue [:pick $ugValue 0 ([:len $ugValue]-3)]}
        :local ugRow [/ip firewall address-list find where list="uvpn-guard-lock" and comment=$ugOwner and address=$ugValue]
        :if ([:len $ugRow]=0) do={
            :set ugRow [/ip firewall address-list add list=uvpn-guard-lock address=$ugValue comment=$ugOwner]
        }
        :set ugKeep ($ugKeep,$ugRow)
    }
    :foreach ugRow in=$ugOld do={
        :if (!($ugRow in $ugKeep)) do={/ip firewall address-list remove $ugRow}
    }
    :put ("UvpnC guard policy updated, mode=" . $ugMode)
} else={
:local ugPre [/tool fetch url=("http://" . $ugHost . ":9091/api/native/upgrade-check") src-address=$ugGateway output=user as-value idle-timeout=3s duration=4s]
:local ugData [:deserialize from=json value=($ugPre->"data")]
:if (($ugData->"ready")!=true || ($ugData->"trial")!=false) do={:error "UvpnC health check failed"}
:local ugAnswer [:resolve domain-name=$ugTest server=$ugHost type=ipv4]
:if ([:typeof $ugAnswer]!="ip") do={:error "Container DNS check failed"}

:local ugFail [:pick [/ip firewall filter find where dynamic=no] 0]
:local ugMark [:pick [/ip firewall mangle find where dynamic=no] 0]
:local ugNat [:pick [/ip firewall nat find where dynamic=no] 0]
:local ugRaw [:pick [/ip firewall raw find where dynamic=no] 0]
:onerror ugError in={
    # Bind root, data and image layers to their filesystems, not to USB enumeration.
    :local ugC [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
    :local ugMounts [:tostr [/container get $ugC mountlists]]
    :local ugDataMount [/container mounts find where list=$ugMounts and dst="/etc/mihomo"]
    :if ([:len $ugDataMount]!=1) do={:error "Expected a unique data mount"}
    :local ugPaths ([:tostr [/container get $ugC root-dir]],[:tostr [/container mounts get $ugDataMount src]],[:tostr [/container get $ugC layer-dir]])
    :local ugIndex 10
    :foreach ugPath in=$ugPaths do={
        :set ugIndex ($ugIndex+1)
        :local ugP [:tostr $ugPath]
        :if ([:pick $ugP 0 1]="/") do={:set ugP [:pick $ugP 1 [:len $ugP]]}
        :local ugSlash [:find $ugP "/"]
        :if ([:typeof $ugSlash]="num") do={
            :local ugDisk [:pick $ugP 0 $ugSlash]
            :if ($ugDisk!="universal-vpn" && $ugDisk!="flash") do={
                :local ugD [/disk find where mount-point=$ugDisk and mounted=yes]
                :if ([:len $ugD]!=1 || !($ugDisk~"^[a-zA-Z0-9_-]+\$")) do={:error "Ambiguous disk path"}
                :local ugUUID [:tostr [/disk get $ugD fs-uuid]]
                :if ([:len $ugUUID]<8 || !($ugUUID~"^[a-zA-Z0-9-]+\$")) do={:error "External disk must have a stable fs-uuid"}
                :if ([:len [/disk find where fs-uuid=$ugUUID and mounted=yes]]!=1) do={:error "Duplicate filesystem UUID"}
                /ip firewall address-list add list=uvpn-guard-drive address=("127.0.0." . $ugIndex) disabled=yes comment=("uvpn-guard/v1 disk," . $ugUUID . "," . $ugDisk)
            }
        }
    }
    :foreach ugItem in=$ugSources do={
        /ip firewall address-list add list=uvpn-guard-lock address=$ugItem comment=$ugOwner
    }
    # Start conservatively until the first coherent RouterOS scope snapshot.
    /ip firewall address-list add list=uvpn-guard-full address=0.0.0.0/0 comment=$ugOwner
    /ip firewall address-list add list=uvpn-guard-meta address=127.0.0.1 disabled=yes comment="uvpn-guard/v1 scope initial"
    /ip firewall address-list add list=uvpn-guard-ok address=0.0.0.0/0 timeout=25s comment=$ugOwner
    /ip firewall raw add chain=uvpn-guard-down src-address-list=!uvpn-guard-lock action=return comment=$ugOwner
    /ip firewall raw add chain=uvpn-guard-down src-address-list=uvpn-guard-bypass action=return comment=$ugOwner
    /ip firewall raw add chain=uvpn-guard-down dst-address-list=uvpn-guard-prefix action=drop comment=$ugOwner
    /ip firewall raw add chain=uvpn-guard-down src-address-list=!uvpn-guard-full action=return comment=$ugOwner
    :foreach ugProto in={"tcp";"udp"} do={
        /ip firewall raw add chain=uvpn-guard-down protocol=$ugProto dst-port=53 action=drop comment=$ugOwner
    }
    /ip firewall raw add chain=uvpn-guard-down dst-address-type=local action=return comment=$ugOwner
    :foreach ugLocal in={"10.0.0.0/8";"172.16.0.0/12";"192.168.0.0/16";"169.254.0.0/16";"224.0.0.0/3"} do={
        /ip firewall raw add chain=uvpn-guard-down dst-address=$ugLocal action=return comment=$ugOwner
    }
    /ip firewall raw add chain=uvpn-guard-down action=drop comment=$ugOwner
    /ip firewall filter add chain=uvpn-guard-wan dst-address=198.18.0.0/15 action=drop comment=$ugOwner
    /ip firewall filter add chain=uvpn-guard-wan dst-address=$ugHost action=drop comment=$ugOwner
    /ip firewall filter add chain=uvpn-guard-wan src-address-list=!uvpn-guard-lock action=return comment=$ugOwner
    /ip firewall filter add chain=uvpn-guard-wan src-address-list=uvpn-guard-bypass action=return comment=$ugOwner
    /ip firewall filter add chain=uvpn-guard-wan src-address-list=uvpn-guard-full action=drop comment=$ugOwner
    /ip firewall filter add chain=uvpn-guard-wan dst-address-list=uvpn-guard-prefix action=drop comment=$ugOwner
    /ip firewall filter add chain=uvpn-guard-wan action=return comment=$ugOwner
    :foreach ugProto in={"tcp";"udp"} do={
        :if ($ugDNS="router") do={
            /ip firewall nat add chain=uvpn-guard-dns protocol=$ugProto dst-port=53 action=redirect to-ports=53 comment=$ugOwner
        } else={
            /ip firewall nat add chain=uvpn-guard-dns protocol=$ugProto dst-port=53 action=dst-nat to-addresses=$ugDNS to-ports=53 comment=$ugOwner
        }
    }
    /ip firewall nat add chain=uvpn-guard-dns action=return comment=$ugOwner
    /ip firewall filter add chain=forward in-interface-list=LAN out-interface-list=WAN src-address-list=uvpn-main-lan action=jump jump-target=uvpn-guard-wan comment="uvpn-guard/v1 wan" place-before=$ugFail
    :local ugRawID [/ip firewall raw add chain=prerouting in-interface-list=LAN src-address-list=uvpn-main-lan dst-address-list=!uvpn-guard-ok action=jump jump-target=uvpn-guard-down comment="uvpn-guard/v1 raw"]
    :if ([:len $ugRaw]=0) do={:set ugRaw [:pick [/ip firewall raw find where chain="uvpn-guard-down" and comment=$ugOwner] 0]}
    /ip firewall raw move $ugRawID destination=$ugRaw
    /ip firewall nat add chain=dstnat in-interface-list=LAN src-address-list=uvpn-main-lan dst-address-list=!uvpn-guard-ok action=jump jump-target=uvpn-guard-dns comment="uvpn-guard/v1 dns" place-before=$ugNat
    :local ugMarkID [/ip firewall mangle add chain=prerouting in-interface-list=LAN src-address-list=uvpn-main-lan dst-address-list=!uvpn-guard-ok action=accept comment="uvpn-guard/v1 route"]
    :if ([:len $ugMark]>0) do={/ip firewall mangle move $ugMarkID destination=$ugMark}
    /tool netwatch add name=uvpn-guard type=dns host=$ugTest dns-server=$ugHost record-type=A src-address=$ugGateway interval=5s timeout=2s start-delay=1s startup-delay=1s comment=$ugOwner test-script={
        :local ugLease [/ip firewall address-list find where list="uvpn-guard-ok" and comment="uvpn-guard/v1" and dynamic=yes]
        :local ugProof [/ip firewall address-list find where list="uvpn-guard-proof" and comment="uvpn-guard/v1" and dynamic=yes]
        :local ugHealthy false
        :local ugMiss [/ip firewall address-list find where list="uvpn-guard-miss" and comment="uvpn-guard/v1" and dynamic=yes]
        :if ($status="up") do={
            :do {
                :local ugN [/tool netwatch find where name="uvpn-guard" and comment="uvpn-guard/v1"]
                :local ugVeth [/interface veth find where name="uvpn-main-veth" and running=yes]
                :local ugIP [/tool netwatch get $ugN dns-server]
                :local ugGW [/tool netwatch get $ugN src-address]
                :local ugCIDR [:tostr [/interface veth get $ugVeth address]]
                :if ([:toip [:pick $ugCIDR 0 [:find $ugCIDR "/"]]]=$ugIP && [:len [/container find where name="universal-vpn-core" and running=yes and interface="uvpn-main-veth"]]=1) do={
                    # RouterOS can still see the process while its data disk is gone.
                    :local ugC [/container find where name="universal-vpn-core" and running=yes and interface="uvpn-main-veth"]
                    :local ugMounts [:tostr [/container get $ugC mountlists]]
                    :local ugDataMount [/container mounts find where list=$ugMounts and dst="/etc/mihomo"]
                    :if ([:len $ugDataMount]!=1) do={:error "Missing data mount"}
                    :local ugPaths ([:tostr [/container get $ugC root-dir]],[:tostr [/container mounts get $ugDataMount src]],[:tostr [/container get $ugC layer-dir]])
                    :local ugIndex 10
                    :local ugMatched 0
                    :foreach ugPath in=$ugPaths do={
                        :set ugIndex ($ugIndex+1)
                        :local ugP [:tostr $ugPath]
                        :if ([:pick $ugP 0 1]="/") do={:set ugP [:pick $ugP 1 [:len $ugP]]}
                        :local ugSlash [:find $ugP "/"]
                        :if ([:typeof $ugSlash]="num") do={
                            :local ugDisk [:pick $ugP 0 $ugSlash]
                            :if ($ugDisk!="universal-vpn" && $ugDisk!="flash") do={
                                :local ugID [/ip firewall address-list find where list="uvpn-guard-drive" and disabled=yes and address=("127.0.0." . $ugIndex)]
                                :if ([:len $ugID]!=1) do={:error "Unbound volume"}
                                :local ugInfo [:toarray [/ip firewall address-list get $ugID comment]]
                                :local ugUUID [:tostr ($ugInfo->1)]
                                :if (($ugInfo->0)!="uvpn-guard/v1 disk" || [:len $ugUUID]<8) do={:error "Invalid volume identity"}
                                :local ugD [/disk find where fs-uuid=$ugUUID and mounted=yes]
                                :if ([:len $ugD]!=1 || [/disk get $ugD mount-point]!=$ugDisk || [/disk get $ugD mount-read-only]=true) do={:error "Storage missing, moved or read-only"}
                                :set ugMatched ($ugMatched+1)
                            }
                        }
                    }
                    :if ($ugMatched!=[:len [/ip firewall address-list find where list="uvpn-guard-drive"]]) do={:error "Storage mapping changed"}
                    :local ugFetch [/tool fetch url=("http://" . $ugIP . ":9091/api/native/upgrade-check") src-address=$ugGW output=user as-value idle-timeout=2s duration=3s]
                    :local ugResult [:deserialize from=json value=($ugFetch->"data")]
                    :set ugHealthy ((($ugResult->"ready")=true) && (($ugResult->"trial")=false))
                }
            } on-error={:set ugHealthy false}
        }
        # Learn stable generation names only from the managed mark rules.
        # During a two-generation transition retain the previous complete map.
        :if ($ugHealthy) do={
            :do {
                :local ugKey "none"
                :local ugFull false
                :local ugStable true
                :foreach ugRule in=[/ip firewall mangle find where action=mark-routing and !disabled and comment~"^uvpn-main: rust clients "] do={
                    :local ugTable [:tostr [/ip firewall mangle get $ugRule new-routing-mark]]
                    :if ($ugTable~"^uvpn-rc-[0-9a-f]+" && [:len $ugTable]=20) do={
                        :if ($ugKey!="none" && $ugKey!=$ugTable) do={:set ugStable false}
                        :set ugKey $ugTable
                        :if ([/ip firewall mangle get $ugRule src-address-list]="uvpn-main-lan" && [:len [:tostr [/ip firewall mangle get $ugRule dst-address-list]]]=0) do={:set ugFull true}
                    }
                }
                :local ugSlot [/ip firewall address-list find where list="uvpn-guard-meta" and address="127.0.0.1" and disabled=yes and comment~"^uvpn-guard/v1 scope "]
                :local ugNew ("uvpn-guard/v1 scope " . $ugKey . "-" . [:tostr $ugFull])
                :if ($ugStable && [:len $ugSlot]=1 && [/ip firewall address-list get $ugSlot comment]!=$ugNew) do={
                    :foreach ugKind in={"prefix";"full";"bypass"} do={
                        :local ugSource ($ugKey . "-prefixes")
                        :if ($ugKind="full") do={:set ugSource ($ugKey . "-vpn")}
                        :if ($ugKind="bypass") do={:set ugSource ($ugKey . "-wan")}
                        :local ugDest ("uvpn-guard-" . $ugKind)
                        :local ugSet [:toarray ""]
                        :if ($ugFull && $ugKind="full") do={
                            :set ugSet [:toarray "0.0.0.0/0"]
                        } else={
                            :if ($ugKey!="none") do={
                                :foreach ugSrc in=[/ip firewall address-list find where list=$ugSource and !dynamic and !disabled and comment~"^uvpn-main: rust clients "] do={
                                    :set ugSet ($ugSet,[:tostr [/ip firewall address-list get $ugSrc address]])
                                }
                            }
                        }
                        :local ugWas [/ip firewall address-list find where list=$ugDest and comment="uvpn-guard/v1"]
                        :foreach ugA in=$ugSet do={
                            :if ([:len [/ip firewall address-list find where list=$ugDest and address=$ugA and comment="uvpn-guard/v1"]]=0) do={
                                /ip firewall address-list add list=$ugDest address=$ugA comment="uvpn-guard/v1"
                            }
                        }
                        :foreach ugR in=$ugWas do={
                            :local ugVal [:tostr [/ip firewall address-list get $ugR address]]
                            :if (!($ugVal in $ugSet)) do={/ip firewall address-list remove $ugR}
                        }
                    }
                    /ip firewall address-list set $ugSlot comment=$ugNew
                }
            } on-error={:log warning "UvpnC guard: scope snapshot unavailable"}
        }
        :if ($ugHealthy) do={
            :if ([:len $ugMiss]>0) do={/ip firewall address-list remove $ugMiss}
            :if ([:len $ugLease]=1) do={
                /ip firewall address-list set $ugLease timeout=17s
            } else={
                :if ([:len $ugProof]=1) do={
                    /ip firewall address-list add list=uvpn-guard-ok address=0.0.0.0/0 timeout=17s comment="uvpn-guard/v1"
                    /ip firewall address-list remove $ugProof
                    :log info "UvpnC guard: normal routing restored"
                } else={
                    /ip firewall address-list add list=uvpn-guard-proof address=127.0.0.1 timeout=12s comment="uvpn-guard/v1"
                }
            }
        } else={
            :if ([:len $ugProof]>0) do={/ip firewall address-list remove $ugProof}
            :if ([:len $ugLease]=1) do={
                :if ([:len $ugMiss]=1) do={
                    /ip firewall address-list remove $ugLease
                    /ip firewall address-list remove $ugMiss
                    :log warning "UvpnC guard: emergency routing active"
                } else={
                    /ip firewall address-list add list=uvpn-guard-miss address=127.0.0.1 timeout=9s comment="uvpn-guard/v1"
                }
            }
        }
    }
} do={
    /tool netwatch remove [find where name="uvpn-guard" and comment=$ugOwner]
    /ip firewall mangle remove [find where comment="uvpn-guard/v1 route"]
    /ip firewall nat remove [find where comment="uvpn-guard/v1 dns"]
    /ip firewall raw remove [find where comment="uvpn-guard/v1 raw"]
    /ip firewall filter remove [find where comment="uvpn-guard/v1 wan"]
    /ip firewall nat remove [find where chain="uvpn-guard-dns" and comment=$ugOwner]
    /ip firewall filter remove [find where chain="uvpn-guard-wan" and comment=$ugOwner]
    /ip firewall raw remove [find where chain="uvpn-guard-down" and comment=$ugOwner]
    /ip firewall address-list remove [find where list~"^uvpn-guard-" and comment=$ugOwner]
    /ip firewall address-list remove [find where list="uvpn-guard-drive" and disabled=yes and comment~"^uvpn-guard/v1 disk,"]
    /ip firewall address-list remove [find where list="uvpn-guard-meta" and disabled=yes and comment~"^uvpn-guard/v1 scope "]
    :error ("UvpnC guard installation failed: " . $ugError)
}
:put ("UvpnC guard installed, mode=" . $ugMode)
}
} do={
    :foreach id in=[/ip firewall nat find where comment=$tag and chain=dstnat and to-addresses=$vIp and dst-port=53 and to-ports=53 and src-address-list="uvpn-main-lan"] do={ /ip firewall nat remove $id }
    :foreach id in=[/ip firewall filter find where comment=$tag and chain=forward and (in-interface="uvpn-main-br" or out-interface="uvpn-main-br")] do={ /ip firewall filter remove $id }
    :foreach id in=[/ip route find where comment=$tag and gateway=$vIp and dst-address="198.18.0.0/16" and routing-table="main"] do={ /ip route remove $id }
    :error ("Activation failed; activation rules removed: " . $ugActivation)
}
:put "Client IPv4 DNS interception and Fake-IP route enabled."
}
