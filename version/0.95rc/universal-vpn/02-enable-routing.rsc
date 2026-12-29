{
# Universal VPN Core 0.95rc. Enable routing only after readiness checks.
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
        :if ([/file get $fileId contents] != "uvpnc-0.95rc") do={ :error "A different release owns this folder. Use its own scripts." }
        :if ([:len $base] > 0) do={ :error "More than one installation marker" }
        :set base $folder
    }
}
:if ([:len $base] = 0) do={ :error "Missing 0.95rc marker. Check the disk before proceeding." }
:local root ($base . "/rootfs")
:local data ($base . "/data")
:local instance [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
:if ([:len $instance] = 1) do={
    :local rootPath [:tostr [/container get $instance root-dir]]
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
:do {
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
} on-error={
    :foreach id in=[/ip firewall nat find where comment=$tag and chain=dstnat and to-addresses=$vIp and dst-port=53 and to-ports=53 and src-address-list="uvpn-main-lan"] do={ /ip firewall nat remove $id }
    :foreach id in=[/ip firewall filter find where comment=$tag and chain=forward and (in-interface="uvpn-main-br" or out-interface="uvpn-main-br")] do={ /ip firewall filter remove $id }
    :foreach id in=[/ip route find where comment=$tag and gateway=$vIp and dst-address="198.18.0.0/16" and routing-table="main"] do={ /ip route remove $id }
    :error "Activation failed; activation rules removed"
}
:put "Client IPv4 DNS interception and Fake-IP route enabled."
}
