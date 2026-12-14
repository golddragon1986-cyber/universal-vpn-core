{
# Universal VPN Core 0.75b only. This permanently deletes the mounted data.
# Set the one-use confirmation in the same terminal before importing.
:global uvpnRemove075
:if ($uvpnRemove075 != "DELETE-0.75b") do={ :error "Back up first. Set :global uvpnRemove075 \"DELETE-0.75b\" before importing this file" }
:set uvpnRemove075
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
        :if ([/file get $fileId contents] != "uvpnc-0.75b") do={ :error "A different release owns this folder. Use its own scripts." }
        :if ([:len $base] > 0) do={ :error "More than one installation marker" }
        :set base $folder
    }
}
:if ([:len $base] = 0) do={ :error "Missing 0.75b marker. Check the disk before proceeding." }
:local root ($base . "/rootfs")
:local data ($base . "/data")
:local instance [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
:if ([:len $instance] = 1) do={
    :local rootPath [:tostr [/container get $instance root-dir]]
    :if ($rootPath != $root && $rootPath != ("/" . $root)) do={ :error "Unexpected container root directory" }
    :if ([:tostr [/container get $instance mountlists]] != "uvpn-main" || [:tostr [/container get $instance envlists]] != "uvpn-main") do={ :error "Unexpected container environment or mount lists" }
}
:local tagBase "uvpn-main: base"
:local rustTag "^uvpn-main: rust clients [0-9a-f]+:[0-9]+\$"
# Verify ownership and shared resources before interrupting service.
:if ([:len $instance] > 1 || [:len [/container find where name="universal-vpn-core"]] != [:len $instance]) do={ :error "Unexpected container identity" }
:foreach id in=[/container find] do={
    :if ([/container get $id name] != "universal-vpn-core") do={
        :if ([/container get $id interface] = "uvpn-main-veth") do={ :error "Another container uses the interface" }
        :local otherRoot [:tostr [/container get $id root-dir]]
        :if ([:pick $otherRoot 0 1] = "/") do={ :set otherRoot [:pick $otherRoot 1 [:len $otherRoot]] }
        :if ($otherRoot = $base || [:pick $otherRoot 0 ([:len $base] + 1)] = ($base . "/")) do={ :error "Another container uses the installation folder" }
        :foreach group in=[/container get $id mountlists] do={ :if ($group = "uvpn-main") do={ :error "Another container uses the mount list" } }
        :foreach group in=[/container get $id envlists] do={ :if ($group = "uvpn-main") do={ :error "Another container uses the environment list" } }
    }
}
:foreach id in=[/container mounts find] do={
    :local sourcePath [:tostr [/container mounts get $id src]]
    :if ([:pick $sourcePath 0 1] = "/") do={ :set sourcePath [:pick $sourcePath 1 [:len $sourcePath]] }
    :if ([/container mounts get $id list] = "uvpn-main") do={
        :if ($sourcePath != $data || [/container mounts get $id dst] != "/etc/mihomo") do={ :error "Unexpected VPN mount" }
    } else={
        :if ($sourcePath = $base || [:pick $sourcePath 0 ([:len $base] + 1)] = ($base . "/")) do={ :error "Other mount uses VPN storage" }
    }
}
:if ([:len $instance] = 1 && [:len [/container mounts find where list="uvpn-main"]] != 1) do={ :error "Missing or ambiguous VPN data mount" }
:foreach id in=[/container envs find where list="uvpn-main"] do={
    :local envKey [/container envs get $id key]
    :if ($envKey != "MIHOMO_ROUTEROS_REST_PASSWORD" && $envKey != "MIHOMO_ROUTEROS_REST_CA") do={ :error "Unexpected keys in the environment list" }
}
# Do not reset a service subsequently assigned to other administrators.
:foreach id in=[/ip service find where name="www-ssl" and dynamic=no and certificate="uvpn-main-rest"] do={
    :local allowed [:tostr [/ip service get $id available-from]]
    :if ([/ip service get $id port] != 8443 || ($allowed != "172.31.41.2/32" && $allowed != "172.31.41.2")) do={ :error "REST service ownership changed" }
}
:foreach id in=[/interface bridge find where name="uvpn-main-br"] do={
    :if ([/interface bridge get $id comment] != $tagBase) do={ :error "Bridge ownership changed" }
    :foreach portId in=[/interface bridge port find where bridge="uvpn-main-br"] do={
        :if ([/interface bridge port get $portId interface] != "uvpn-main-veth") do={ :error "Another port uses the VPN bridge" }
    }
    :foreach addrId in=[/ip address find where interface="uvpn-main-br"] do={
        :if ([/ip address get $addrId comment] != $tagBase || [:tostr [/ip address get $addrId address]] != "172.31.41.1/24") do={ :error "Unexpected address on VPN bridge" }
    }
}
:foreach id in=[/interface veth find where name="uvpn-main-veth"] do={
    :if ([/interface veth get $id comment] != $tagBase) do={ :error "Veth ownership changed" }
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
:if ([:len $instance] = 1) do={
    :if ([/container get $instance running] = true) do={ /container stop $instance }
    :local deadline ([/system resource get uptime] + 2m)
    :while ([/container get $instance stopped] != true) do={
        :if ([/system resource get uptime] >= $deadline) do={ :error "Container is not stopped. Check status and retry." }
        :delay 1s
    }
    :if ([/container get $instance start-on-boot] = true) do={ /container set $instance start-on-boot=no }
}
:local tag "uvpn-main: routing"
:foreach id in=[/ip firewall nat find where comment=$tag and chain=dstnat and to-addresses="172.31.41.2" and dst-port=53] do={ /ip firewall nat remove $id }
:foreach id in=[/ip firewall filter find where comment=$tag and chain=forward and (in-interface="uvpn-main-br" or out-interface="uvpn-main-br")] do={ /ip firewall filter remove $id }
:foreach id in=[/ip route find where comment=$tag and gateway="172.31.41.2" and dst-address="198.18.0.0/16"] do={ /ip route remove $id }
# Detach scenario/client ingress before deleting chains, routes and tables.
:foreach id in=[/ip firewall mangle find where comment~$rustTag and action=jump and jump-target~"^uvpn-rc-"] do={ /ip firewall mangle remove $id }
:foreach id in=[/ip firewall mangle find where comment~$rustTag and chain~"^uvpn-rc-"] do={ /ip firewall mangle remove $id }
:foreach id in=[/ip firewall nat find where comment~$rustTag and chain=dstnat and src-address-list~"^uvpn-rc-"] do={ /ip firewall nat remove $id }
:foreach id in=[/ip firewall filter find where comment~$rustTag and chain=forward] do={ /ip firewall filter remove $id }
:foreach id in=[/ip firewall address-list find where comment~$rustTag and list~"^uvpn-rc-"] do={ /ip firewall address-list remove $id }
:foreach id in=[/ip route find where comment~$rustTag and routing-table~"^uvpn-rc-"] do={ /ip route remove $id }
:foreach id in=[/routing table find where name~"^uvpn-rc-" and comment~$rustTag] do={ /routing table remove $id }
:foreach id in=[/ip route find where comment="uvpn-main: native route" and gateway="172.31.41.2" and routing-table="main"] do={ /ip route remove $id }
:if ([:len [/routing table find where name="uvpn-main-direct" and comment=$tagBase]] = 1) do={
    :foreach id in=[/routing rule find where table="uvpn-main-direct" and comment="uvpn-main: native return" and src-address="172.31.41.2/32"] do={ /routing rule remove $id }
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
    :while ([:len [/container find where name="universal-vpn-core"]] > 0) do={
        :if ([/system resource get uptime] >= $deadline) do={ :error "Container removal pending; retry after it completes" }
        :delay 1s
    }
}
:foreach id in=[/container mounts find where list="uvpn-main"] do={ /container mounts remove $id }
:foreach id in=[/container envs find where list="uvpn-main"] do={ /container envs remove $id }
# Close REST before removing the input filter.
:foreach id in=[/ip service find where name="www-ssl" and dynamic=no and certificate="uvpn-main-rest"] do={
    /ip service set $id disabled=yes port=443 certificate=none available-from=""
}
:foreach id in=[/user find where name="uvpn-main-panel" and group="uvpn-main-rest"] do={ /user remove $id }
:if ([:len [/user find where group="uvpn-main-rest"]] = 0) do={
    :foreach id in=[/user group find where name="uvpn-main-rest"] do={ /user group remove $id }
}
:foreach id in=[/certificate find where name="uvpn-main-rest" and common-name="172.31.41.1"] do={ /certificate remove $id }
:foreach id in=[/certificate find where name="uvpn-main-ca" and common-name="UvpnC-Local-CA"] do={ /certificate remove $id }
:foreach id in=[/ip firewall nat find where comment=$tagBase] do={ /ip firewall nat remove $id }
:foreach id in=[/ip firewall filter find where comment=$tagBase] do={ /ip firewall filter remove $id }
:foreach id in=[/ip firewall address-list find where list="uvpn-main-lan" and (comment=$tagBase or comment~"^uvpn-main: client [0-9a-f]+ [|] " or comment="uvpn-main: clients list marker")] do={ /ip firewall address-list remove $id }
:foreach id in=[/ip firewall address-list find where list="uvpn-main-management" and comment~"^uvpn-main: management [0-9a-f]+ [0-9]+\$"] do={ /ip firewall address-list remove $id }
:foreach id in=[/ip address find where interface="uvpn-main-br" and address="172.31.41.1/24" and comment=$tagBase] do={ /ip address remove $id }
:foreach id in=[/interface bridge port find where bridge="uvpn-main-br" and interface="uvpn-main-veth"] do={ /interface bridge port remove $id }
:foreach id in=[/interface bridge find where name="uvpn-main-br" and comment=$tagBase] do={ /interface bridge remove $id }
:foreach id in=[/interface veth find where name="uvpn-main-veth" and comment=$tagBase] do={ /interface veth remove $id }
# Only this marker authorizes deletion, never a similarly named directory.
:local marker ($base . "/universal-vpn.install-marker")
:if ([/file get [find where name=$marker] contents] != "uvpnc-0.75b") do={ :error "Installation marker changed" }
:foreach id in=[/file find where (name=$root or name=$data) and (type="directory" or type="container store")] do={ /file remove $id }
:if ([:len [/file find where name=$root or name=$data]] > 0) do={ :error ("Working files remain in " . $base) }
/file remove [find where name=$marker]
:put ("Universal VPN Core 0.75b removed, including user data. Release files retained in " . $base)
}
