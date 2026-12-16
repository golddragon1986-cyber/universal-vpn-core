{
# Universal VPN Core 0.76b. This is not an uninstaller.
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
:if ([:len $instance] != 1) do={ :error "0.76b container missing" }
:if ([:len [/ip firewall mangle find where comment~"^uvpn-main: rust clients "]] > 0 || [:len [/ip route find where comment="uvpn-main: native route"]] > 0 || [:len [/routing rule find where comment="uvpn-main: native return"]] > 0) do={
    :error "Select DIRECT and remove client overrides and exported routes in the panel before disabling routing"
}
:local tag "uvpn-main: routing"
:foreach id in=[/ip firewall nat find where comment=$tag and chain=dstnat and to-addresses="172.31.41.2" and dst-port=53] do={ /ip firewall nat remove $id }
:foreach id in=[/ip firewall filter find where comment=$tag and chain=forward and (in-interface="uvpn-main-br" or out-interface="uvpn-main-br")] do={ /ip firewall filter remove $id }
:foreach id in=[/ip route find where comment=$tag and gateway="172.31.41.2" and dst-address="198.18.0.0/16"] do={ /ip route remove $id }
:put "Installer DNS and Fake-IP routing disabled. Refresh client DNS caches and connections."
}
