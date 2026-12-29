{
:local uxCore [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $uxCore]!=1) do={:error "service unavailable"}
:local uxRoot [:tostr [/container get $uxCore root-dir]]
:if (!($uxRoot~"^/([a-zA-Z0-9._-]+/)?universal-vpn/rootfs(-[a-zA-Z0-9_-]+)?\$") || $uxRoot~"/[.][.]?/") do={:error "custom storage"}
:foreach uxOther in=[/container find] do={
    :if ([/container get $uxOther "downloading/extracting"]=true) do={:error "extraction in progress"}
}
:if ([:len [/file find where name="uvpn-upgrade/state.txt"]]>0) do={:error "upgrade in progress"}
:local uxBase [:pick $uxRoot 1 ([:find $uxRoot "/rootfs"]+1)]
:local uxSpace [/system resource get free-hdd-space]
:if ($uxBase!="universal-vpn/" && $uxBase!="flash/universal-vpn/") do={
    :local uxVolume [:pick $uxBase 0 [:find $uxBase "/"]]
    :local uxDisk [/disk find where mount-point=$uxVolume and mounted=yes and mount-filesystem=yes]
    :if ([:len $uxDisk]!=1 || [/disk get $uxDisk mount-read-only]!=false || [/disk get $uxDisk type]="tmpfs") do={:error "volume unavailable"}
    :set uxSpace [/disk get $uxDisk free]
}
:local uxDeleted false
:local uxOut ($uxBase . "|" . [/container get $uxCore image-id] . "|" . $uxSpace . "|" . [/container get $uxCore container-size])
:foreach uxFile in=[/file find where name~"^(.*[/])?universal-vpn/(uvpnc-|universal-vpn-core-)[a-zA-Z0-9._-]+[.]tar\$"] do={
    :local uxPath [/file get $uxFile name]
    :local uxName [:pick $uxPath [:len $uxBase] [:len $uxPath]]
    :if ([:pick $uxPath 0 [:len $uxBase]]=$uxBase && $uxName~"^(universal-vpn-core-|uvpnc-)[a-zA-Z0-9._-]+[.]tar\$" && [/file get $uxFile type]=".tar file") do={
        :local uxSize [/file get $uxFile size]
        :local uxDate [:tostr [/file get $uxFile last-modified]]
        :local uxKey [:tostr $uxFile]
        :local uxInUse false
        :foreach uxMount in=[/container mounts find] do={
            :if ([/container mounts get $uxMount src]=("/" . $uxPath) || [/container mounts get $uxMount src]=$uxPath) do={:set uxInUse true}
        }
        :if (!$uxInUse) do={
            :if ([:len $uxOut]>12000) do={:error "list too long"}
            @OPERATE@
            :set uxOut ($uxOut . ";" . $uxName . "|" . $uxSize . "|" . $uxDate . "|" . $uxKey)
        }
    }
}
:if ($uxDeleted) do={:put "removed"} else={:put $uxOut}
}
