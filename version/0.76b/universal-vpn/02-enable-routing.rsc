{
# Universal VPN Core 0.76b. Enable routing only after readiness checks.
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
        :if ([/file get $fileId contents] != "uvpnc-0.76b") do={ :error "A different release owns this folder. Use its own scripts." }
        :if ([:len $base] > 0) do={ :error "More than one installation marker" }
        :set base $folder
    }
}
:if ([:len $base] = 0) do={ :error "Missing 0.76b marker. Check the disk before proceeding." }
:local root ($base . "/rootfs")
:local data ($base . "/data")
:local instance [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
:if ([:len $instance] = 1) do={
    :local rootPath [:tostr [/container get $instance root-dir]]
    :if ($rootPath != $root && $rootPath != ("/" . $root)) do={ :error "Unexpected container root directory" }
    :if ([:tostr [/container get $instance mountlists]] != "uvpn-main" || [:tostr [/container get $instance envlists]] != "uvpn-main") do={ :error "Unexpected container environment or mount lists" }
}
:if ([:len $instance] != 1) do={ :error "Unified container not installed" }
:if ([:len [/interface list find where name=$lan]] != 1) do={ :error "LAN interface list missing" }
:if ([:len [/ip route find where dst-address="198.18.0.0/16"]] > 0 || [:len [/ip firewall nat find where comment=$tag]] > 0 || [:len [/ip firewall filter find where comment=$tag]] > 0) do={ :error "Existing Fake-IP route or activation rules" }
:if ([:len [/ip firewall address-list find where list=$clients]] = 0) do={ :error "Client address list missing; install or migrate the LAN ACL first" }
:put "Waiting for the Rust panel and Mihomo..."
:local panelReady false
:local deadline ([/system resource get uptime] + 5m)
:while (!$panelReady && [/system resource get uptime] < $deadline) do={
    :delay 2s
    :do {
        :local probe [/tool fetch url="http://172.31.41.2:9091/api/lab/status" output=user as-value idle-timeout=5s]
        :local response [:deserialize ($probe->"data") from=json]
        :if (($response->"status") = "ready" && ($response->"panel") = "rust" && ($response->"standalone") = true && ($response->"mihomo_count") = 1) do={ :set panelReady true }
    } on-error={}
}
:if (!$panelReady) do={ :error "The native panel and one Mihomo did not become ready; routing was not enabled" }
:put "Checking DNS at 172.31.41.2..."
:local dnsReady false
:local dnsDeadline ([/system resource get uptime] + 1m)
:while (!$dnsReady && [/system resource get uptime] < $dnsDeadline) do={
    :do {
        :local answer [:resolve domain-name="example.com" server=172.31.41.2 type=ipv4]
        :if ([:typeof $answer] = "ip") do={ :set dnsReady true }
    } on-error={}
    :if (!$dnsReady) do={ :delay 2s }
}
:if (!$dnsReady) do={ :error "Container DNS did not answer; routing was not enabled" }
:local firstFilter [:pick [/ip firewall filter find where dynamic=no] 0]
:local firstNat [:pick [/ip firewall nat find where dynamic=no] 0]
:do {
    /ip route add dst-address=198.18.0.0/16 gateway=172.31.41.2 comment=$tag
    /ip firewall filter add chain=forward in-interface-list=$lan src-address-list=$clients out-interface=uvpn-main-br dst-address=!172.31.41.2 action=accept comment=$tag
    /ip firewall filter add chain=forward in-interface=uvpn-main-br dst-address-list=$clients out-interface-list=$lan connection-state=established,related action=accept comment=$tag
    /ip firewall filter add chain=forward dst-address=198.18.0.0/16 out-interface=uvpn-main-br action=drop comment=$tag
    :if ([:typeof $firstFilter] = "id") do={
        :foreach id in=[/ip firewall filter find where comment=$tag] do={ /ip firewall filter move $id destination=$firstFilter }
    }
    /ip firewall nat add chain=dstnat in-interface-list=$lan src-address-list=$clients protocol=udp dst-port=53 action=dst-nat to-addresses=172.31.41.2 to-ports=53 comment=$tag
    /ip firewall nat add chain=dstnat in-interface-list=$lan src-address-list=$clients protocol=tcp dst-port=53 action=dst-nat to-addresses=172.31.41.2 to-ports=53 comment=$tag
    :if ([:typeof $firstNat] = "id") do={
        :foreach id in=[/ip firewall nat find where comment=$tag] do={ /ip firewall nat move $id destination=$firstNat }
    }
} on-error={
    /ip firewall nat remove [find where comment=$tag]
    /ip firewall filter remove [find where comment=$tag]
    /ip route remove [find where comment=$tag]
    :error "Activation failed; activation rules removed"
}
:put "Client IPv4 DNS interception and Fake-IP route enabled."
}
