{
# Universal VPN Core. This installer must use its matching release and scripts.
# Optional one-shot selector in the caller's terminal: :global uvpn076Package "upx"
:global uvpn076Package
:local variant "plain"
:if ([:len [:tostr $uvpn076Package]] > 0) do={ :set variant [:tostr $uvpn076Package] }
:set uvpn076Package
:if ($variant != "plain" && $variant != "upx") do={ :error "Choose plain or upx" }
:local tag "v0.76b"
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
:local upx ($variant = "upx")
:local ramSlot "uvpn076ram"
:local internal "universal-vpn"
:if ([:len [/file find where name="flash"]] > 0) do={ :set internal "flash/universal-vpn" }
:if ($upx) do={
    # 01 requires 47/80 MiB after the small scripts, with 1 MiB extra here.
    :set required 50331648
    :local downloadRam 100663296
    :if ($arch = "arm64") do={
        :set required 84934656
        :set downloadRam 201326592
    }
    :if ([/system resource get free-memory] < $downloadRam) do={
        :error ("UPX needs " . ($downloadRam / 1048576) . " MiB of free RAM before download")
    }
    :if ([:len [/disk find where slot=$ramSlot or mount-point=$ramSlot]] > 0 || [:len [/file find where name=$ramSlot]] > 0) do={ :error "uvpn076ram already exists. Check its owner before retrying." }
    :if ([:len [/container find where extracting=yes]] > 0) do={ :error "Another container is extracting" }
}
:local target ""
:local eligible 0
:local internalFits ([/system resource get free-hdd-space] >= $required)
:local folders [:toarray ""]
:set ($folders->$internal) true
:foreach disk in=[/disk find where mount-filesystem=yes] do={
    :local mount [/disk get $disk mount-point]
    :if ([:len $mount] > 0 && $mount != "flash") do={
        :local folder ($mount . "/universal-vpn")
        :set ($folders->$folder) true
        :if ([/disk get $disk fs] = "ext4" && [/disk get $disk mount-read-only] = false && [/disk get $disk free] >= $required) do={
            :set target $folder
            :set eligible ($eligible + 1)
        }
    }
}
:if ($upx && $internalFits) do={
    :set target $internal
} else={
    :if ($eligible > 1) do={ :error "Multiple suitable ext4 disks. Use the manual installer." }
    :if ($eligible = 0) do={
        :if (!$internalFits) do={ :error ("Need " . ($required / 1048576) . " MiB on internal storage or a writable ext4 disk") }
        :set target $internal
    }
}
:if ([:len [/file find where name=$target]] > 0) do={ :error ("Target already exists: " . $target . ". Clean installation only.") }
:if ($upx) do={
    :foreach folder,present in=$folders do={
        :foreach suffix in={"01-install.rsc";"rootfs";"data";"universal-vpn.install-marker";$image;("universal-vpn-core-" . $model . ".tar")} do={
            :if ([:len [/file find where name=($folder . "/" . $suffix)]] > 0) do={ :error ("Existing installation files in " . $folder . ". Check before installing UPX.") }
        }
    }
}

# Use GitHub's asset API. Direct browser links can exceed the redirect limit.
:local metadata
:do {
    :local response [/tool fetch url=($api . "/tags/" . $tag) output=user as-value check-certificate=yes]
    :set metadata [:deserialize ($response->"data") from=json]
} on-error={ :error "Could not read the v0.76b release from GitHub" }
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
# The initial v0.76b asset 01 uses higher ARMv7 UPX limits.
:local armUpxSetup "https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/73d9366be06ef37d9f251765ea051349ede182f5/version/0.76b/universal-vpn/01-install.rsc"
:local ramId
:local releaseRam do={
    :if ([:typeof $owned] != "id") do={ :return false }
    :local found [/disk find where slot=$slotName and type="tmpfs"]
    :if ([:len $found] != 1 || [:pick $found 0] != $owned) do={ :error "RAM disk identity changed; not removing it" }
    :if ([:len [/container find where name="universal-vpn-core" and extracting=yes]] > 0) do={
        :put "Extraction still in progress. Retained uvpn076ram."
        :return false
    }
    /disk remove $owned
    :return true
}
:put ("Universal VPN Core " . $tag . " | " . $image . " | " . $target)
:onerror setupError in={
    :if ($upx) do={
        /disk add type=tmpfs slot=$ramSlot tmpfs-max-size=48M smb-sharing=no media-sharing=no
        :set ramId [:pick [/disk find where slot=$ramSlot and type="tmpfs"] 0]
        :if ([:typeof $ramId] != "id") do={ :error "Cannot identify UPX RAM disk" }
        :local deadline ([/system resource get uptime] + 10s)
        :while ([:len [/file find where name=$ramSlot and type="disk"]] = 0 && [/system resource get uptime] < $deadline) do={ :delay 250ms }
        :if ([/disk get $ramId mount-point] != $ramSlot || [:len [/file find where name=$ramSlot and type="disk"]] != 1) do={ :error "RAM disk not mounted" }
        :local archive ($ramSlot . "/" . $image)
        :if (($sizes->$image) > 33554432) do={ :error "Unexpected UPX TAR size" }
        :put ("Downloading " . $image . " to RAM")
        /tool fetch url=($api . "/assets/" . ($ids->$image)) http-header-field="Accept: application/octet-stream" dst-path=$archive check-certificate=yes
        :if ([/file get [find where name=$archive] size] != ($sizes->$image)) do={ :error "Incomplete UPX TAR" }
        :set files {"01-install.rsc";"02-enable-routing.rsc";"03-disable-routing.rsc";"04-uninstall.rsc"}
    }
    /file add name=$target type=directory
    :foreach key in=$files do={
        :local destination ($target . "/" . $key)
        :local fileBytes ($sizes->$key)
        :do {
            :if ($upx && $arch = "arm" && $key = "01-install.rsc") do={
                :set fileBytes 20710
                /tool fetch url=$armUpxSetup dst-path=$destination check-certificate=yes
            } else={
                /tool fetch url=($api . "/assets/" . ($ids->$key)) http-header-field="Accept: application/octet-stream" dst-path=$destination check-certificate=yes
            }
        } on-error={ :error ("Download failed: " . $key . ". Inspect the incomplete folder " . $target) }
        :local fileId [/file find where name=$destination]
        :if ([:len $fileId] != 1 || [/file get $fileId size] != $fileBytes) do={ :error ("Invalid download: " . $key) }
    }
    /import file-name=($target . "/01-install.rsc")
} do={
    :if ($upx) do={ :do { $releaseRam owned=$ramId slotName=$ramSlot } on-error={ :put "Check uvpn076ram before retrying." } }
    :error ("Setup failed: " . $setupError)
}
:if ($upx) do={
    :if ([$releaseRam owned=$ramId slotName=$ramSlot] != true) do={ :error "UPX staging not released. Check uvpn076ram." }
}
:local instance [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
:if ([:len $instance] != 1 || [/container get $instance start-on-boot] != true) do={ :error "Image verification did not complete" }
/container start $instance
/import file-name=($target . "/02-enable-routing.rsc")
:put ("Universal VPN Core " . $tag . " installed in " . $target)
:foreach rule in=[/ip firewall nat find where comment="uvpn-main: base" and chain=dstnat and protocol=tcp and dst-port=19091] do={
    :put ("Panel from LAN: http://" . [/ip firewall nat get $rule dst-address] . ":19091/")
}
}
