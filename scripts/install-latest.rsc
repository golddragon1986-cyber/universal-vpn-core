{
# Universal VPN Core. This installer must use its matching release and scripts.
# Optional one-shot selector in the caller's terminal: :global uvpn075Package "upx"
:global uvpn075Package
:local variant "plain"
:if ([:len [:tostr $uvpn075Package]] > 0) do={ :set variant [:tostr $uvpn075Package] }
:set uvpn075Package
:if ($variant != "plain" && $variant != "upx") do={ :error "Choose plain or upx" }
:local tag "v0.75b"
:local api "https://api.github.com/repos/golddragon1986-cyber/universal-vpn-core/releases"
:local arch [/system resource get architecture-name]
:local model "armv7"
:local required 268435456
:if ($arch = "arm64") do={ :set model "arm64"; :set required 335544320 } else={
    :if ($arch != "arm") do={ :error "Universal VPN Core requires RouterOS ARM or ARM64" }
}
:if ([/system device-mode get container] != true || [/system device-mode get fetch] != true) do={ :error "Enable container and fetch in device mode first" }
:if ([:len [/container find where name="universal-vpn-core" or interface="uvpn-main-veth"]] > 0 || [:len [/interface find where name="uvpn-main-veth" or name="uvpn-main-br"]] > 0 || [:len [/container mounts find where list="uvpn-main"]] > 0 || [:len [/container envs find where list="uvpn-main"]] > 0) do={
    :error "Clean installation only. Back up the current version and use its own uninstaller first."
}
:local image ("universal-vpn-core-" . $model)
:if ($variant = "upx") do={ :set image ($image . "-upx") }
:set image ($image . ".tar")
:local target ""
:local eligible 0
:foreach disk in=[/disk find where mount-filesystem=yes] do={
    :local mount [/disk get $disk mount-point]
    :if ([:len $mount] > 0 && $mount != "flash" && [/disk get $disk fs] = "ext4" && [/disk get $disk mount-read-only] = false && [/disk get $disk free] >= $required) do={
        :set target ($mount . "/universal-vpn")
        :set eligible ($eligible + 1)
    }
}
:if ($eligible > 1) do={ :error "Multiple suitable ext4 disks. Use the manual installer." }
:if ($eligible = 0) do={
    :if ([/system resource get free-hdd-space] < $required) do={ :error "Insufficient storage. Attach an ext4 disk." }
    :set target "universal-vpn"
    :if ([:len [/file find where name="flash"]] > 0) do={ :set target "flash/universal-vpn" }
}
:if ([:len [/file find where name=$target]] > 0) do={ :error ("Target already exists: " . $target . ". Clean installation only.") }

# Use GitHub's asset API. Direct browser links can exceed the redirect limit.
:local metadata
:do {
    :local response [/tool fetch url=($api . "/tags/" . $tag) output=user as-value check-certificate=yes]
    :set metadata [:deserialize ($response->"data") from=json]
} on-error={ :error "Could not read the v0.75b release from GitHub" }
:if (($metadata->"tag_name") != $tag || ($metadata->"draft") = true) do={ :error "Unexpected release" }
:local files {"01-install.rsc";"02-enable-routing.rsc";"03-disable-routing.rsc";"04-uninstall.rsc";$image}
:local ids [:toarray ""]
:local sizes [:toarray ""]
:foreach item in=($metadata->"assets") do={
    :local key ($item->"name")
    :if (($item->"state") = "uploaded") do={
        :set ($ids->$key) ($item->"id")
        :set ($sizes->$key) ($item->"size")
    }
}
:foreach key in=$files do={
    :if ([:typeof ($ids->$key)] != "num" || [:typeof ($sizes->$key)] != "num" || ($sizes->$key) < 1) do={ :error ("Missing release asset: " . $key) }
}
:put ("Universal VPN Core " . $tag . " | " . $image . " | " . $target)
/file add name=$target type=directory
:foreach key in=$files do={
    :local destination ($target . "/" . $key)
    :do {
        /tool fetch url=($api . "/assets/" . ($ids->$key)) http-header-field="Accept: application/octet-stream" dst-path=$destination check-certificate=yes
    } on-error={ :error ("Download failed: " . $key . ". Inspect the incomplete folder " . $target) }
    :local fileId [/file find where name=$destination]
    :if ([:len $fileId] != 1 || [/file get $fileId size] != ($sizes->$key)) do={ :error ("Invalid download: " . $key) }
}
/import file-name=($target . "/01-install.rsc")
:local instance [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
:if ([:len $instance] != 1 || [/container get $instance start-on-boot] != true) do={ :error "Image verification did not complete" }
/container start $instance
/import file-name=($target . "/02-enable-routing.rsc")
:put ("Universal VPN Core " . $tag . " installed in " . $target)
:foreach rule in=[/ip firewall nat find where comment="uvpn-main: base" and chain=dstnat and protocol=tcp and dst-port=19091] do={
    :put ("Panel from LAN: http://" . [/ip firewall nat get $rule dst-address] . ":19091/")
}
}
