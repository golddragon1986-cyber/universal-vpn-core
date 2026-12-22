{
# Universal VPN Core. This installer must use its matching release and scripts.
# Optional one-shot selector in the caller's terminal: :global uvpn083Package "upx"
:global uvpn083Package
:local variant "plain"
:if ([:len [:tostr $uvpn083Package]] > 0) do={ :set variant [:tostr $uvpn083Package] }
:set uvpn083Package
:if ($variant != "plain" && $variant != "upx") do={ :error "Choose plain or upx" }
:local tag "v0.83b"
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
:local upx ($variant = "upx")
:local ramSlot "uvpn083ram"
:local plain ("universal-vpn-core-" . $model . ".tar")
:local packed ("universal-vpn-core-" . $model . "-upx.tar")
:local image $plain
:if ($upx) do={ :set image $packed }
:local internal "universal-vpn"
:if ([:len [/file find where name="flash"]] > 0) do={ :set internal "flash/universal-vpn" }
:if (!$upx && [:len [/file find where name=($ramSlot . "/" . $packed)]] > 0) do={ :error "A staged UPX TAR already exists. Check uvpn083ram first." }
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
    :if ([:len [/disk find where slot=$ramSlot or mount-point=$ramSlot]] > 0 || [:len [/file find where name=$ramSlot]] > 0) do={ :error "uvpn083ram already exists. Check its owner before retrying." }
    :if ([:len [/container find where extracting=yes]] > 0) do={ :error "Another container is extracting" }
}
:local target ""
:local eligible 0
:local internalFits ([/system resource get free-hdd-space] >= $required)
:local folders [:toarray ""]
:set ($folders->"universal-vpn") true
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
:foreach folder,present in=$folders do={
    :foreach suffix in={"01-install.rsc";"rootfs";"data";"universal-vpn.install-marker";$plain;$packed} do={
        :if ([:len [/file find where name=($folder . "/" . $suffix)]] > 0) do={ :error ("Existing installation files in " . $folder . ". Clean installation only.") }
    }
}

:if ([:len [/system script find where name="uvpn-main-veth-change"]] > 0 || [:len [/system scheduler find where name="uvpn-main-veth-change"]] > 0 || [:len [/ip firewall address-list find where list="uvpn-main-veth-request"]] > 0) do={
    :error "A VETH change script, scheduler or request list already exists. Clean installation only."
}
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
} on-error={ :error "Could not read the v0.83b release from GitHub" }
:if (($metadata->"tag_name") != $tag || ($metadata->"draft") = true) do={ :error "Unexpected release" }
:local files {"01-install.rsc";"02-enable-routing.rsc";"03-disable-routing.rsc";"04-uninstall.rsc";$image}
# Pin the GitHub asset digests to this build. Check sizes on disk separately.
:local expectedHashes {"01-install.rsc"="sha256:1dbbdca53cbd664023e0698d7372e38171b1ecf223a03820b24e3fb99dd31b05";"02-enable-routing.rsc"="sha256:513c9ea16cc9e85d14f9efa6e144817f7c8290a976e16c65f73dcc25005df28b";"03-disable-routing.rsc"="sha256:fcb6c536b90724b5e17aaeb7a95eece152289c260dc04b9c647c7d725dbbf990";"04-uninstall.rsc"="sha256:d12a4f3418f62540584e4ac0f8ce6e5a8c0b91995ace7494c3dd1ea44261677f";"universal-vpn-core-arm64-upx.tar"="sha256:40d7afbe65fa951212597eee6506a8c4bfceefb35e6ce929c5eb0b81c2caf406";"universal-vpn-core-arm64.tar"="sha256:b7d61a4b6ba49d319330423d695f1b276a8e5404fa7f1db4a2f66be26efae754";"universal-vpn-core-armv7-upx.tar"="sha256:0757bffb58968d2bf9a41efed9e257caf10d07898f4062b840a304dc16a5328e";"universal-vpn-core-armv7.tar"="sha256:df231390f441b26f2a93cc25d44cf60f26a0e4d82197ae4e5240b7814f982768"}
:local sizes {"01-install.rsc"=48275;"02-enable-routing.rsc"=11648;"03-disable-routing.rsc"=9272;"04-uninstall.rsc"=21656;"universal-vpn-core-arm64-upx.tar"=21913600;"universal-vpn-core-arm64.tar"=30187520;"universal-vpn-core-armv7-upx.tar"=20346880;"universal-vpn-core-armv7.tar"=29521920}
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
:local ramId
:local releaseRam do={
    :if ([:typeof $owned] != "id") do={ :return false }
    :local found [/disk find where slot=$slotName and type="tmpfs"]
    :if ([:len $found] != 1 || [:pick $found 0] != $owned) do={ :error "RAM disk identity changed; not removing it" }
    :if ([:len [/container find where name="universal-vpn-core" and extracting=yes]] > 0) do={
        :put "Extraction still in progress. Retained uvpn083ram."
        :return false
    }
    :foreach item in=[/file find where name~"^uvpn083ram/"] do={
        :if ([/file get $item name] != ($slotName . "/" . $tarName)) do={ :error "Unexpected files. Retained uvpn083ram." }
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
            /tool fetch url=($api . "/assets/" . ($ids->$key)) http-header-field="Accept: application/octet-stream" dst-path=$destination check-certificate=yes
        } on-error={ :error ("Download failed: " . $key . ". Inspect the incomplete folder " . $target) }
        :local fileId [/file find where name=$destination]
        :if ([:len $fileId] != 1 || [/file get $fileId size] != $fileBytes) do={ :error ("Invalid download: " . $key) }
    }
    :set uvpnVethAddress $vCidr
    :set uvpnVethGateway $vGw
    :set uvpnVethNoPrompt $vQuiet
    /import file-name=($target . "/01-install.rsc")
} do={
    :set uvpnVethAddress
    :set uvpnVethGateway
    :set uvpnVethNoPrompt
    :if ($upx) do={ :do { $releaseRam owned=$ramId slotName=$ramSlot tarName=$image } on-error={ :put "Check uvpn083ram before retrying." } }
    :error ("Setup failed: " . $setupError)
}
:if ($upx) do={
    :if ([$releaseRam owned=$ramId slotName=$ramSlot tarName=$image] != true) do={ :error "UPX staging not released. Check uvpn083ram." }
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
