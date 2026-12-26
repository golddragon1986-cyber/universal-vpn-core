{
# Universal VPN Core. This installer must use its matching release and scripts.
# One-shot overrides. Omit either to select it in the terminal.
:global uvpn09Package
:global uvpn09Disk
:local variant [:tostr $uvpn09Package]
:local diskChoice [:tostr $uvpn09Disk]
:set uvpn09Package
:set uvpn09Disk
:if ([:len $variant] > 0 && $variant != "plain" && $variant != "upx") do={ :error "Choose plain or upx" }
:local tag "v0.9b"
:local api "https://api.github.com/repos/golddragon1986-cyber/universal-vpn-core/releases"
:local arch [/system resource get architecture-name]
:local model "armv7"
:local fullBytes 104857600
:local upxBytes 52428800
:if ($arch = "arm64") do={
    :set model "arm64"
} else={
    :if ($arch != "arm") do={ :error "Universal VPN Core requires RouterOS ARM or ARM64" }
}
:if ([/system device-mode get container] != true || [/system device-mode get fetch] != true) do={ :error "Enable container and fetch in device mode first" }
:if ([:len [/container find where name="universal-vpn-core" or interface="uvpn-main-veth"]] > 0 || [:len [/interface find where name="uvpn-main-veth" or name="uvpn-main-br"]] > 0 || [:len [/container mounts find where list="uvpn-main"]] > 0 || [:len [/container envs find where list="uvpn-main"]] > 0) do={
    :error "Clean installation only. Back up the current version and use its own uninstaller first."
}
:local ramSlot "uvpn09ram"
:local plain ("universal-vpn-core-" . $model . ".tar")
:local packed ("universal-vpn-core-" . $model . "-upx.tar")
:local ramBytes {"universal-vpn-core-arm64-upx.tar"=125829120;"universal-vpn-core-arm64.tar"=62914560;"universal-vpn-core-armv7-upx.tar"=104857600;"universal-vpn-core-armv7.tar"=50331648}
:local ramPeaks {"universal-vpn-core-arm64-upx.tar"="97.1";"universal-vpn-core-arm64.tar"="48.9";"universal-vpn-core-armv7-upx.tar"="81.8";"universal-vpn-core-armv7.tar"="38.7"}
:local fullRam ($ramBytes->$plain)
:local upxRam ($ramBytes->$packed)
:local internal "universal-vpn"
:if ([:len [/file find where name="flash"]] > 0) do={ :set internal "flash/universal-vpn" }

# Keep the actual mount point and RouterOS disk ID, never a path typed by the user.
:local freeByName [:toarray ""]
:local diskIds [:toarray ""]
:local folders [:toarray ""]
:set ($folders->"universal-vpn") true
:set ($folders->$internal) true
:if ([:len [/file find where name=$internal]] = 0) do={
    :set ($freeByName->"internal") [/system resource get free-hdd-space]
}
:foreach disk in=[/disk find where mount-filesystem=yes] do={
    :local mount [/disk get $disk mount-point]
    :if ([:len $mount] > 0 && $mount != "flash") do={
        :local folder ($mount . "/universal-vpn")
        :set ($folders->$folder) true
        :local usableName ($mount != "internal" && $mount != "." && $mount != ".." && [:typeof [:find $mount "/"]] = "nil")
        :local writable ($usableName && [/disk get $disk mounted] = true && [/disk get $disk type] != "tmpfs" && [/disk get $disk fs] = "ext4" && [/disk get $disk mount-read-only] = false)
        :if ($writable && [:len [/file find where name=$folder]] = 0) do={
            :set ($freeByName->$mount) [/disk get $disk free]
            :set ($diskIds->$mount) $disk
        }
    }
}
:foreach folder,present in=$folders do={
    :foreach suffix in={"01-install.rsc";"rootfs";"data";"universal-vpn.install-marker";$plain;$packed} do={
        :if ([:len [/file find where name=($folder . "/" . $suffix)]] > 0) do={ :error ("Existing installation files in " . $folder . ". Clean installation only.") }
    }
}

:if ([:len [/system script find where name="uvpn-main-veth-change"]] > 0 || [:len [/system scheduler find where name="uvpn-main-veth-change"]] > 0 || [:len [/ip firewall address-list find where list="uvpn-main-veth-request"]] > 0) do={
    :error "A VETH change script, scheduler or request list already exists. Clean installation only."
}
# Only a disabled, unassigned HTTPS service may be used. Its address list
# is preserved by 01 and restored by the matching 04.
:local checkRest do={
    :local svc [/ip service find where name="www-ssl" and dynamic=no]
    :if ([:len $svc] != 1) do={ :error "RouterOS HTTPS service unavailable" }
    :if ([/ip service get $svc disabled] != true || [/ip service get $svc port] != 443 || [/ip service get $svc certificate] != "none") do={
        :error "www-ssl is already configured; cannot provision an isolated REST endpoint"
    }
    :if ([:len [/ip service find where disabled=no and port=8443]] > 0) do={ :error "REST port 8443 is already in use" }
    :local prior [/ip service get $svc available-from]
    :if ([:len $prior] > 0) do={
        :local encoded [:serialize value=$prior to=json options=json.no-string-conversion]
        :if ([:typeof $prior] != "array" || [:len $encoded] >= 60000) do={ :error "Cannot save www-ssl address restrictions" }
        :local decoded [:deserialize value=$encoded from=json options=json.no-string-conversion]
        :if ([:tostr $decoded] != [:tostr $prior]) do={ :error "Cannot restore www-ssl address restrictions" }
    }
    :return [:pick $svc 0]
}
:local restService [$checkRest]
# Both prompts run before the first download or write. Numbers refer only to
# this menu. An unattended installation must use stable mount names.
:local askNumber do={
    :local reply ""
    :while (true) do={
        :onerror inputError in={
            :set reply [:terminal/ask $1]
        } do={ :error "No interactive terminal. Set uvpn09Package and uvpn09Disk before import." }
        # Enter returns an empty string. A missing terminal returns nil.
        :if ([:typeof $reply] != "str") do={ :error "No interactive terminal. Set uvpn09Package and uvpn09Disk before import." }
        :if ($reply = "0") do={ :error "Installation cancelled" }
        :if ([:len $reply] = 0) do={ :return $3 }
        :local number [:tonum $reply]
        :if ([:typeof $number] = "num" && [:tostr $number] = $reply && $number >= 1 && $number <= $2) do={ :return $number }
        :put ("Choose a number from 1 to " . $2 . ", or 0 to cancel.")
    }
}
:local required $fullBytes
:local diskOrder {"internal"}
:foreach key,diskId in=$diskIds do={ :set diskOrder ($diskOrder,$key) }
:local promptImage ([:len $variant] = 0)
:local downloadRam $fullRam
:local fullPeak ($ramPeaks->$plain)
:local upxPeak ($ramPeaks->$packed)
:local target ""
:while ([:len $target] = 0) do={
    # Derive defaults from the same eligible disks presented in the next menu.
    :local freeRam [/system resource get free-memory]
    :local fullDisks [:toarray ""]
    :local upxDisks [:toarray ""]
    :foreach key in=$diskOrder do={
        :local freeBytes ($freeByName->$key)
        :if ([:typeof $freeBytes] = "num" && ([:len $diskChoice] = 0 || $key = $diskChoice)) do={
            :if ($freeRam >= $fullRam && $freeBytes >= $fullBytes) do={ :set fullDisks ($fullDisks,$key) }
            :if ($freeRam >= $upxRam && $freeBytes >= $upxBytes) do={ :set upxDisks ($upxDisks,$key) }
        }
    }
    :if ($promptImage) do={
        :put ("Universal VPN Core " . $tag . " | " . $model)
        :put "Disk minimum includes 15 MiB for subscriptions and logs."
        :put "Free RAM = 0.81b peak + 20%, rounded up to 4 MiB steps."
        :put "In those tests Full staged the TAR on disk, UPX in RAM."
        :put ("1. Full (uncompressed) - " . ($fullBytes / 1048576) . " MiB disk, " . ($fullRam / 1048576) . " MiB free RAM")
        :put ("   Previous RAM peak: " . $fullPeak . " MiB")
        :put ("2. UPX (compressed) - " . ($upxBytes / 1048576) . " MiB disk, " . ($upxRam / 1048576) . " MiB free RAM")
        :put ("   Previous RAM peak: " . $upxPeak . " MiB")
        :if ([:len $fullDisks] = 0 && [:len $upxDisks] = 0) do={ :error "No image fits. Check free disk space and RAM." }
        :local firstImage 1
        :if ([:len $fullDisks] = 0) do={ :set firstImage 2 }
        :local pickImage [$askNumber ("Image [1-2, Enter=" . $firstImage . ", 0 cancels]: ") 2 $firstImage]
        :set variant "plain"
        :if ($pickImage = 2) do={ :set variant "upx" }
    }
    :set required $fullBytes
    :set downloadRam $fullRam
    :local choices $fullDisks
    :if ($variant = "upx") do={
        :set required $upxBytes
        :set downloadRam $upxRam
        :set choices $upxDisks
    }
    :if ([:len $diskChoice] = 0 && [:len $choices] > 0) do={
        :put ("Installation disk - " . ($required / 1048576) . " MiB free required")
        :local index 0
        :foreach key in=$choices do={
            :set index ($index + 1)
            :local title $key
            :if ($key = "internal") do={ :set title "Internal" }
            :local freeMiB (($freeByName->$key) / 1048576)
            :put ($index . ". " . $title . " - " . $freeMiB . " MiB free")
        }
        :local pickDisk [$askNumber "Disk number [Enter=1, 0 cancels]: " $index 1]
        :set diskChoice [:pick $choices ($pickDisk - 1)]
    }
    :if ([:len $choices] > 0) do={
        :set target ($diskChoice . "/universal-vpn")
        :if ($diskChoice = "internal") do={ :set target $internal }
    } else={
        :if ($freeRam < $downloadRam) do={
            :put ($variant . " needs " . ($downloadRam / 1048576) . " MiB of free RAM before download")
        } else={
            :put ("No suitable target for " . $variant . ". Need " . ($required / 1048576) . " MiB on internal storage or a writable ext4 disk.")
        }
        :if (!$promptImage) do={ :error "Check the selected disk, free space and RAM." }
        :put "Choose a different image."
    }
}
:local image $plain
:if ($variant = "upx") do={ :set image $packed }
:if ([:len [/disk find where slot=$ramSlot or mount-point=$ramSlot]] > 0 || [:len [/file find where name=$ramSlot]] > 0) do={ :error "uvpn09ram already exists. Check its owner before retrying." }
:if ([:len [/container find where extracting=yes]] > 0) do={ :error "Another container is extracting" }
# A drive may have been unplugged during a prompt or a download.
:local checkTarget do={
    :if ([:len [/file find where name=$4]] > 0) do={ :error ("Target already exists: " . $4) }
    :if ($1 = "internal") do={
        :if ([/system resource get free-hdd-space] < $3) do={ :error "Insufficient internal storage" }
    } else={
        :local found [/disk find where mount-point=$1 and mounted=yes and mount-filesystem=yes]
        :if ([:len $found] != 1 || [:pick $found 0] != $2) do={ :error "Selected disk changed or unmounted" }
        :if ([/disk get $2 fs] != "ext4" || [/disk get $2 mount-read-only] != false || [/disk get $2 type] = "tmpfs" || [:typeof [/disk get $2 free]] != "num" || [/disk get $2 free] < $3) do={ :error "Selected disk is no longer suitable" }
    }
}
$checkTarget $diskChoice ($diskIds->$diskChoice) $required $target
:local validateVeth do={
    :local vOut {"ok"=false}
    :local vWhy "Use IPv4 or IPv4/prefix, prefix 8 to 30"
    :onerror vErr in={
        :local vText [:tostr $cidr]
        :local vG [:tostr $gw]
        :local vSlash [:find $vText "/"]
        :local vBits "24"
        :if ([:typeof $vSlash]="num") do={
            :set vBits [:pick $vText ($vSlash+1) [:len $vText]]
            :set vText [:pick $vText 0 $vSlash]
        }
        :local vP [:tonum $vBits]
        :local vIP [:toip $vText]
        :if ([:typeof $vIP]!="ip" || [:tostr $vIP]!=$vText || [:typeof $vP]!="num" || [:tostr $vP]!=$vBits || $vP<8 || $vP>30) do={ :error "cidr" }
        :local vMask (255.255.255.255 << (32-$vP))
        :local vLo ($vIP & $vMask)
        :local vHi ($vLo | (~$vMask))
        :set vWhy "The entire VETH subnet must be private (RFC1918)"
        :if (!(($vLo in 10.0.0.0/8 && $vHi in 10.0.0.0/8) || ($vLo in 172.16.0.0/12 && $vHi in 172.16.0.0/12) || ($vLo in 192.168.0.0/16 && $vHi in 192.168.0.0/16))) do={ :error "private" }
        :set vWhy "Use two different host addresses in the same subnet"
        :if ([:len $vG]=0) do={
            :set vG [:tostr ($vLo | 0.0.0.1)]
            :if ($vG=$vText) do={ :set vG [:tostr ($vLo | 0.0.0.2)] }
        }
        :local vGW [:toip $vG]
        :if ([:typeof $vGW]!="ip" || [:tostr $vGW]!=$vG || $vGW=$vIP || ($vGW & $vMask)!=$vLo || $vIP=$vLo || $vIP=$vHi || $vGW=$vLo || $vGW=$vHi) do={ :error "gateway" }
        :local vC ($vText . "/" . $vBits)
        :if ($shape != true) do={
        :local vHit do={
            :local vValues $1
            :if ([:typeof $vValues]!="array") do={ :set vValues [:toarray [:tostr $1]] }
            :foreach vPart in=$vValues do={
                :local vS [:tostr $vPart]
                :foreach vSep in={"%";"@"} do={
                    :local vCut [:find $vS $vSep]
                    :if ([:typeof $vCut]="num") do={ :set vS [:pick $vS 0 $vCut] }
                }
                :local vA [:toip $vS]
                :local vZ $vA
                :local vI [:find $vS "/"]
                :local vJ [:find $vS "-"]
                :if ([:typeof $vI]="num") do={
                    :local vN [:tonum [:pick $vS ($vI+1) [:len $vS]]]
                    :local vM 0.0.0.0
                    :if ($vN>0) do={ :set vM (255.255.255.255 << (32-$vN)) }
                    :set vA ([:toip [:pick $vS 0 $vI]] & $vM)
                    :set vZ ($vA | (~$vM))
                }
                :if ([:typeof $vJ]="num") do={
                    :set vA [:toip [:pick $vS 0 $vJ]]
                    :set vZ [:toip [:pick $vS ($vJ+1) [:len $vS]]]
                }
                :if ([:typeof $vA]="ip" && [:typeof $vZ]="ip" && $vA<=$3 && $vZ>=$2) do={ :return true }
            }
            :return false
        }
        :local vB "uvpn-main-br"
        :local vTag "uvpn-main: base"
        :if ($owned && [:len [/interface bridge port find where bridge="uvpn-main-br" and interface="uvpn-main-veth" and disabled=yes and comment=$vTag]]=1) do={ :set vB "uvpn-main-veth" }
        :local vOld ""
        :local vNet ""
        :local vBridge ""
        :local vSeen false
        :set vWhy "Conflicting or changed VETH address"
        :foreach vId in=[/interface veth find] do={
            :local vR [/interface veth get $vId]
            :local vList ($vR->"address")
            :if ($owned && ($vR->"name")="uvpn-main-veth") do={
                :if ([:len $vList]!=1 || ($vR->"disabled") || ($vR->"comment")!=$vTag) do={ :error "veth" }
                :local vOC [:tostr ($vList->0)]
                :local vOG [:tostr ($vR->"gateway")]
                :local vI [:find $vOC "/"]
                :set vOld [:pick $vOC 0 $vI]
                :local vTail [:pick $vOC $vI [:len $vOC]]
                :set vBridge ($vOG . $vTail)
                :local vN [:tonum [:pick $vTail 1 [:len $vTail]]]
                :set vNet ([:tostr ([:toip $vOld] & (255.255.255.255 << (32-$vN)))] . $vTail)
                :local vOI [:tostr $oldip]
                :local vCheck [:tostr $oldgw]
                :if (([:len $vOI]>0 && $vOI!=$vOld && $vOI!=$vOC) || ([:len $vCheck]>0 && $vCheck!=$vOG && $vCheck!=$vBridge)) do={ :error "stale" }
                :if ($vC=$vOC && $vG=$vOG) do={ :error "unchanged" }
            } else={ :if ([$vHit $vList $vLo $vHi]) do={ :error "used" } }
        }
        :set vWhy "Conflicting or changed router address"
        :foreach vId in=[/ip address find] do={
            :local vR [/ip address get $vId]
            :if ($owned && ($vR->"interface")=$vB) do={
                :if ($vSeen || [:tostr ($vR->"address")]!=$vBridge || ($vR->"disabled") || ($vR->"comment")!=$vTag) do={ :error "bridge" }
                :set vSeen true
            } else={ :if ([$vHit ($vR->"address") $vLo $vHi]) do={ :error "ip" } }
        }
        :if ($owned && (!$vSeen || [:len $vOld]=0)) do={ :error "missing" }
        :set vWhy "Subnet overlaps a route"
        :foreach vId in=[/ip route find where dst-address!=0.0.0.0/0] do={
            :local vDst [:tostr [/ip route get $vId dst-address]]
            :if ([$vHit $vDst $vLo $vHi]) do={
                :if (!$owned || $vDst!=$vNet || ![/ip route get $vId dynamic] || [:tostr [/ip route get $vId gateway]]!=$vB) do={ :error "route" }
            }
        }
        :set vWhy "Subnet overlaps a DHCP lease or pool"
        :foreach vR in=[/ip dhcp-server lease print as-value proplist=address,active-address] do={
            :if ([$vHit ($vR->"address") $vLo $vHi] || [$vHit ($vR->"active-address") $vLo $vHi]) do={ :error "lease" }
        }
        :foreach vId in=[/ip pool find] do={
            :if ([$vHit [/ip pool get $vId ranges] $vLo $vHi]) do={ :error "pool" }
        }
        :set vWhy "Subnet overlaps an ARP entry"
        :foreach vR in=[/ip arp print as-value proplist=address,interface] do={
            :local vA ($vR->"address")
            :if ([$vHit $vA $vLo $vHi] && !($owned && ($vR->"interface")=$vB && [:tostr $vA]=$vOld)) do={ :error "arp" }
        }
        :set vWhy "Subnet overlaps a managed client list"
        :foreach vId in=[/ip firewall address-list find where list="uvpn-main-lan" or list="uvpn-main-management" or comment~"^uvpn-main: rust clients "] do={
            :if ([$vHit [/ip firewall address-list get $vId address] $vLo $vHi]) do={ :error "list" }
        }
        :set vWhy "Subnet contains a router DNS server"
        :if ([$vHit [/ip dns get servers] $vLo $vHi] || [$vHit [/ip dns get dynamic-servers] $vLo $vHi]) do={ :error "dns" }
        }
        :set vOut {"ok"=true;"cidr"=$vC;"ip"=$vText;"gateway"=$vG;"bridge"=($vG . "/" . $vBits);"network"=([:tostr $vLo] . "/" . $vBits)}
    } do={ :set vOut {"ok"=false;"error"=$vWhy} }
    :return $vOut
}
# One-shot input. No user-supplied value becomes executable RouterOS code.
:global uvpnVethAddress
:global uvpnVethGateway
:global uvpnVethNoPrompt
:local vRequest [:tostr $uvpnVethAddress]
:local vRequestedGw [:tostr $uvpnVethGateway]
:local vQuiet ($uvpnVethNoPrompt = true)
:set uvpnVethAddress
:set uvpnVethGateway
:set uvpnVethNoPrompt
:if ([:len $vRequest] = 0) do={ :set vRequest "172.31.41.2/24" }
:local vResult [$validateVeth cidr=$vRequest gw=$vRequestedGw owned=false]
:while (($vResult->"ok") != true) do={
    :put ("VETH: " . ($vResult->"error") . ". Choose another container address.")
    :if ($vQuiet) do={ :error "Set uvpnVethAddress and optionally uvpnVethGateway before import" }
    :onerror vInputError in={
        :set vRequest [:terminal/ask "New container IPv4/prefix (e.g. 10.77.88.2/24, empty cancels): "]
    } do={ :error "No interactive terminal. Set uvpnVethAddress and import again." }
    :if ([:len [:tostr $vRequest]] = 0) do={ :error "VETH setup cancelled" }
    :set vRequestedGw [:terminal/ask "Router IPv4 in this subnet (Enter for automatic gateway): "]
    :set vResult [$validateVeth cidr=$vRequest gw=$vRequestedGw owned=false]
}
:local vCidr ($vResult->"cidr")
:local vBridge ($vResult->"bridge")
:local vIp ($vResult->"ip")
:local vGw ($vResult->"gateway")
:local vNet ($vResult->"network")
:put ("VETH " . $vCidr . " | RouterOS " . $vGw . " | network " . $vNet)

# Use GitHub's asset API. Direct browser links can exceed the redirect limit.
:local metadata
:do {
    :local response [/tool fetch url=($api . "/tags/" . $tag) output=user as-value check-certificate=yes]
    :set metadata [:deserialize ($response->"data") from=json options=json.no-string-conversion]
} on-error={ :error "Could not read the v0.9b release from GitHub" }
:if (($metadata->"tag_name") != $tag || ($metadata->"draft") = true) do={ :error "Unexpected release" }
:local files {"02-enable-routing.rsc";"03-disable-routing.rsc";$image}
# Pin the GitHub asset digests to this build. Check sizes on disk separately.
:local expectedHashes {"02-enable-routing.rsc"="sha256:a86574532b46158d2045171c5229595c6bb369fccfcd9aec4549e8e1950844e8";"03-disable-routing.rsc"="sha256:322fb445c2f405ae85f1896ed26d4f77e68a0e27d313014c1f013606beec809e";"universal-vpn-core-arm64-upx.tar"="sha256:112b84b587c4587f6c54650bc55571555300111a0d59b33209d61e1fc36238c9";"universal-vpn-core-arm64.tar"="sha256:fa3f4618507d1b7ee2f6901eb971e4cddbcc7e14658bcc816bb0e1bde74d2c98";"universal-vpn-core-armv7-upx.tar"="sha256:4be044d4981a46dbf656c8ee1788094d379670ed93aa453e5ff475810358e76c";"universal-vpn-core-armv7.tar"="sha256:69d054e22f4c41e7006e1ffe3eafab8b9ad59447d0b2eff278e056f6a4a02c0f"}
:local sizes {"02-enable-routing.rsc"=11645;"03-disable-routing.rsc"=9268;"universal-vpn-core-arm64-upx.tar"=21944320;"universal-vpn-core-arm64.tar"=30228480;"universal-vpn-core-armv7-upx.tar"=20408320;"universal-vpn-core-armv7.tar"=29603840}
:local ids [:toarray ""]
:foreach item in=($metadata->"assets") do={
    :local key ($item->"name")
    :if (($item->"state") = "uploaded" && [:typeof ($sizes->$key)] = "num") do={
        :if ([:typeof ($ids->$key)] = "num") do={ :error ("Duplicate release asset: " . $key) }
        :if (($item->"digest") != ($expectedHashes->$key)) do={ :error ("GitHub SHA-256 mismatch or unavailable: " . $key) }
        :if (($item->"size") != ($sizes->$key)) do={ :error ("GitHub size mismatch: " . $key) }
        :set ($ids->$key) ($item->"id")
    }
}
:foreach key in=$files do={
    :if ([:typeof ($ids->$key)] != "num" || ($ids->$key) < 1) do={ :error ("Missing release asset: " . $key) }
}
# Use a matching installer and uninstaller so the original HTTPS ACL survives.
:local stepRoot "https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.9b/version/0.9b/universal-vpn/"
:local stepBytes {"01-install.rsc"=53531;"04-uninstall.rsc"=22997}
:local stepHashes {"01-install.rsc"="ee46b6a91c78ccfd43573ab723193137f561939682a2d49dfa5440da7de16e282f36e47154c2e25db3220d64441e71d91b2c842e13f7bec16f49a725ea5bf82a";"04-uninstall.rsc"="20cf77943ab0fee2d3be70f72bde5ba272f9bb058b79b116c3659ae8ed921244072f87f0285aaa9000de8056f7dc57dd143f3f0838e0d9552c1f958f2ce494a8"}
:local ramId
:local releaseRam do={
    :if ([:typeof $owned] != "id") do={ :return false }
    :local found [/disk find where slot=$slotName and type="tmpfs"]
    :if ([:len $found] = 0) do={ :return false }
    :if ([:len $found] != 1 || [:pick $found 0] != $owned) do={ :error "RAM disk identity changed; not removing it" }
    :if ([/disk get $owned mount-point] != $slotName) do={ :error "RAM disk mount changed; not removing it" }
    :if ([:len [/container find where extracting=yes]] > 0) do={
        :put "Extraction still in progress. Retained uvpn09ram."
        :return false
    }
    :foreach item in=[/file find where name~"^uvpn09ram/"] do={
        :if ([/file get $item name] != ($slotName . "/" . $tarName)) do={ :error "Unexpected files. Retained uvpn09ram." }
    }
    :do { /disk remove $owned } on-error={ :delay 1s }
    :delay 1s
    :return ([:len [/disk find where slot=$slotName]] = 0)
}
:put ("Universal VPN Core " . $tag . " | " . $image . " | " . $target)
:onerror setupError in={
    $checkTarget $diskChoice ($diskIds->$diskChoice) $required $target
    :if ([/system resource get free-memory] < $downloadRam) do={ :error "Free RAM changed. Run setup again." }
    :if ([:len [/disk find where slot=$ramSlot or mount-point=$ramSlot]] > 0 || [:len [/file find where name=$ramSlot]] > 0) do={ :error "RAM disk name already in use" }
    /disk add type=tmpfs slot=$ramSlot tmpfs-max-size=48M smb-sharing=no media-sharing=no
    :set ramId [:pick [/disk find where slot=$ramSlot and type="tmpfs"] 0]
    :if ([:typeof $ramId] != "id") do={ :error "Cannot identify RAM disk" }
    :local deadline ([/system resource get uptime] + 10s)
    :while ([:len [/file find where name=$ramSlot and type="disk"]] = 0 && [/system resource get uptime] < $deadline) do={ :delay 250ms }
    :if ([/disk get $ramId mount-point] != $ramSlot || [:len [/file find where name=$ramSlot and type="disk"]] != 1) do={ :error "RAM disk not mounted" }
    :local archive ($ramSlot . "/" . $image)
    :if (($sizes->$image) > 33554432) do={ :error "Unexpected TAR size" }
    :put ("Downloading " . $image . " to RAM")
    /tool fetch url=($api . "/assets/" . ($ids->$image)) http-header-field="Accept: application/octet-stream" dst-path=$archive check-certificate=yes
    :if ([/file get [find where name=$archive] size] != ($sizes->$image)) do={ :error "Incomplete TAR" }
    :set files {"02-enable-routing.rsc";"03-disable-routing.rsc"}
    $checkTarget $diskChoice ($diskIds->$diskChoice) $required $target
    /file add name=$target type=directory
    :foreach key in=$files do={
        :local destination ($target . "/" . $key)
        :local fileBytes ($sizes->$key)
        :do {
            /tool fetch url=($api . "/assets/" . ($ids->$key)) http-header-field="Accept: application/octet-stream" dst-path=$destination check-certificate=yes
        } on-error={ :error ("Download failed: " . $key . ". Inspect the incomplete folder " . $target) }
        :local fileId [/file find where name=$destination]
        :if ([:len $fileId] != 1 || [/file get $fileId size] != $fileBytes) do={ :error ("Invalid download: " . $key) }
    }
    :local setupFile ($target . "/01-install.rsc")
    :foreach key in={"04-uninstall.rsc";"01-install.rsc"} do={
        :local destination ($target . "/" . $key)
        /tool fetch url=($stepRoot . $key) dst-path=$destination check-certificate=yes
        :local stepId [/file find where name=$destination]
        :if ([:len $stepId] != 1 || [/file get $stepId size] != ($stepBytes->$key)) do={ :error ("Incomplete setup script: " . $key) }
        :if ([:convert [/file get $stepId contents] from=raw to=hex transform=sha512] != ($stepHashes->$key)) do={ :error ("Setup script SHA-512 mismatch: " . $key) }
    }
    :if ([:pick [/disk find where slot=$ramSlot and type="tmpfs" and mount-point=$ramSlot] 0] != $ramId) do={ :error "RAM disk changed before setup" }
    :set uvpnVethAddress $vCidr
    :set uvpnVethGateway $vGw
    :set uvpnVethNoPrompt $vQuiet
    /import file-name=$setupFile
} do={
    :set uvpnVethAddress
    :set uvpnVethGateway
    :set uvpnVethNoPrompt
    :do { $releaseRam owned=$ramId slotName=$ramSlot tarName=$image } on-error={ :put "Check uvpn09ram before retrying." }
    :error ("Setup failed: " . $setupError)
}
:if ([:len [/disk find where slot=$ramSlot and type="tmpfs"]] > 0) do={ :error "RAM disk not released. Check uvpn09ram." }
:local instance [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
:if ([:len $instance] != 1 || [/container get $instance start-on-boot] != true) do={ :error "Image verification did not complete" }
/container start $instance
/import file-name=($target . "/02-enable-routing.rsc")
:put ("Universal VPN Core " . $tag . " installed in " . $target)
:foreach rule in=[/ip firewall nat find where comment="uvpn-main: base" and chain=dstnat and protocol=tcp and dst-port=19091] do={
    :put ("Panel from LAN: http://" . [/ip firewall nat get $rule dst-address] . ":19091/")
}
}
