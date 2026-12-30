{
# Universal VPN Core 0.97b. Clean installation only. No in-place upgrade.
:local lan "LAN"
:local clients "uvpn-main-lan"
:local tag "uvpn-main: base"
:local arch [/system resource get architecture-name]
# Identical selection before download and before extraction, including CHR.
:local model ""
:if ($arch="arm") do={ :set model "armv7" }
:if ($arch="arm64") do={ :set model "arm64" }
:if (($arch="x86") || ($arch="i386") || ($arch="i686")) do={ :set model "386" }
:if (($arch="x86_64") || ($arch="amd64") || ($arch="x86-64")) do={ :set model "amd64" }
:if ([:len $model] = 0) do={ :error "RouterOS ARM, ARM64, x86 or x86_64 required" }
:local pcModel (($model="386") || ($model="amd64"))
:local fullBytes 89128960
:if ($model="386") do={ :set fullBytes 94371840 }
:if ($model="amd64") do={ :set fullBytes 99614720 }
:local upxBytes 52428800
:if ([/system device-mode get container] != true || [/system device-mode get fetch] != true) do={ :error "Enable container and fetch in device mode first" }
:local plain ("universal-vpn-core-" . $model . ".tar")
:local packed ("universal-vpn-core-" . $model . "-upx.tar")
:local digests {"universal-vpn-core-386-upx.tar"="f8d93578d0702d9f4b28c71ac7981ec563ffdeee7aede891501fde66a367c624";"universal-vpn-core-386.tar"="b139c0b1d9998c3d41c48d9a4bcbd8e7380e9d8385a09bb36d07e5376783736f";"universal-vpn-core-amd64-upx.tar"="05000cec062f88a3a179432db94a44ed0c1e3329bdf84affe32ad2323cc5fb79";"universal-vpn-core-amd64.tar"="627c7e71134aa401b21ab12e04829d45135b6f02c6a4d4563fc710ec57910aca";"universal-vpn-core-arm64-upx.tar"="97aa8d8fef407483d994d6a4cc98aa95f54c42d9b1ef9a9123c61a276235bd37";"universal-vpn-core-arm64.tar"="bd4a9c826fa588f36b6979333d966e3917f26bde18d754c8ec5bf554ce3d2cbf";"universal-vpn-core-armv7-upx.tar"="edb9404863ff292e157348e084a1cdae15d507dee2a6c17d36bc782b257d646a";"universal-vpn-core-armv7.tar"="c22653ed85545a31dbe212e47b98b5d9507e4dde7da6eb25b00db19603db132d"}
:local tarBytes {"universal-vpn-core-386-upx.tar"=23193600;"universal-vpn-core-386.tar"=30218240;"universal-vpn-core-amd64-upx.tar"=24780800;"universal-vpn-core-amd64.tar"=31866880;"universal-vpn-core-arm64-upx.tar"=21975040;"universal-vpn-core-arm64.tar"=30074880;"universal-vpn-core-armv7-upx.tar"=20439040;"universal-vpn-core-armv7.tar"=29337600}
:local ramBytes {"universal-vpn-core-386-upx.tar"=268435456;"universal-vpn-core-386.tar"=201326592;"universal-vpn-core-amd64-upx.tar"=268435456;"universal-vpn-core-amd64.tar"=201326592;"universal-vpn-core-arm64-upx.tar"=125829120;"universal-vpn-core-arm64.tar"=62914560;"universal-vpn-core-armv7-upx.tar"=104857600;"universal-vpn-core-armv7.tar"=50331648}
# The installer only accepts the matching TAR on the dedicated tmpfs.
:local ramSlot "uvpn097ram"
:local ramList [/disk find where slot=$ramSlot and type="tmpfs" and mount-point=$ramSlot and mounted=yes]
:if ([:len $ramList] != 1) do={ :error "Expected a mounted uvpn097ram tmpfs" }
:local ramId [:pick $ramList 0]
:local tarName ""
:foreach item in=[/file find where name~"^uvpn097ram/"] do={
    :local path [/file get $item name]
    :if ($path = ($ramSlot . "/" . $plain)) do={ :set tarName $plain } else={
        :if ($path = ($ramSlot . "/" . $packed)) do={ :set tarName $packed } else={ :error "Unexpected files. Retained uvpn097ram." }
    }
}
:if ([:len $tarName] = 0 || [:len [/file find where name~"^uvpn097ram/"]] != 1) do={ :error "Place exactly one matching TAR on uvpn097ram" }
:local image ($ramSlot . "/" . $tarName)
:local digest ($digests->$tarName)
:local upx ($tarName = $packed)
:local minimum ($fullBytes - 1048576)
:if ($upx) do={ :set minimum ($upxBytes - 1048576) }
:if ([/file get [find where name=$image] size] != ($tarBytes->$tarName)) do={ :error "Invalid 0.97b TAR size" }
# The verified TAR is already resident on tmpfs. Count it once, using its
# exact byte length rather than the size limit of the temporary disk.
:local stageRam (($ramBytes->$tarName) - ($tarBytes->$tarName))
:if ([/system resource get free-memory] < $stageRam) do={
    :error ("Need " . (($ramBytes->$tarName) / 1048576) . " MiB of RAM including the staged TAR")
}
:local releaseRam do={
    :if ([:typeof $owned] != "id") do={ :return false }
    :local found [/disk find where slot=$slotName and type="tmpfs"]
    :if ([:len $found] = 0) do={ :return false }
    :if ([:len $found] != 1 || [:pick $found 0] != $owned) do={ :error "RAM disk identity changed; not removing it" }
    :if ([/disk get $owned mount-point] != $slotName) do={ :error "RAM disk mount changed; not removing it" }
    :if ([:len [/container find where extracting=yes]] > 0) do={
        :put "Extraction still in progress. Retained uvpn097ram."
        :return false
    }
    :foreach item in=[/file find where name~"^uvpn097ram/"] do={
        :if ([/file get $item name] != ($slotName . "/" . $tarName)) do={ :error "Unexpected files. Retained uvpn097ram." }
    }
    :do { /disk remove $owned } on-error={ :delay 1s }
    :delay 1s
    :return ([:len [/disk find where slot=$slotName]] = 0)
}
:local internal "universal-vpn"
:if ([:len [/file find where name="flash"]] > 0) do={ :set internal "flash/universal-vpn" }
:local candidates [:toarray ""]
:set ($candidates->"universal-vpn") false
:set ($candidates->$internal) ([/system resource get free-hdd-space] >= $minimum)
:foreach disk in=[/disk find where mount-filesystem=yes] do={
    :local mount [/disk get $disk mount-point]
    :if ([:len $mount] > 0 && $mount != "flash") do={
        :local folder ($mount . "/universal-vpn")
        :set ($candidates->$folder) ([/disk get $disk mounted] = true && [/disk get $disk type] != "tmpfs" && [/disk get $disk fs] = "ext4" && [/disk get $disk mount-read-only] = false && [/disk get $disk free] >= $minimum)
    }
}
:local base ""
:local writable false
:foreach folder,usable in=$candidates do={
    :foreach suffix in={"rootfs";"layers";"data";"universal-vpn.install-marker"} do={
        :if ([:len [/file find where name=($folder . "/" . $suffix)]] > 0) do={
            :error ("Clean install only. Existing data or marker in " . $folder . ". Back up and remove the previous version using its own uninstaller.")
        }
    }
    :foreach archive in={$plain;$packed} do={
        :if ([:len [/file find where name=($folder . "/" . $archive)]] > 0) do={ :error "Place the TAR on uvpn097ram only" }
    }
    :if ([:len [/file find where name=($folder . "/01-install.rsc")]] = 1) do={
        :if ([:len $base] > 0) do={ :error "Multiple installation folders. Keep one target only." }
        :set base $folder
        :set writable $usable
    }
}
:if ([:len $base] = 0) do={ :error "Place 01-install.rsc in the installation folder" }
:if ([:len $digest] != 64) do={ :error "Use the 0.97b installation script" }
:if (!$writable) do={ :error ("Need " . $minimum . " free bytes after upload on internal storage or a writable ext4 disk") }
:local root ($base . "/rootfs")
:local data ($base . "/data")
:local marker ($base . "/universal-vpn.install-marker")
:if ([:len [/interface list member find where list=$lan and disabled=no]] = 0 || [:len [/interface list find where name="WAN"]] != 1) do={ :error "LAN members and WAN interface list required" }
:if ([:len [/container find where name="universal-vpn-core" or interface="uvpn-main-veth"]] > 0 || [:len [/interface find where name="uvpn-main-veth" or name="uvpn-main-br"]] > 0) do={ :error "Existing container or interface. In-place upgrades are not supported." }
:if ([:len [/container mounts find where list="uvpn-main"]] > 0 || [:len [/container envs find where list="uvpn-main"]] > 0) do={ :error "Existing mount or environment list. Clean installation only." }
:foreach id in=[/container find] do={
    :foreach group in=[/container get $id mountlists] do={ :if ($group = "uvpn-main") do={ :error "Mount list already in use" } }
    :foreach group in=[/container get $id envlists] do={ :if ($group = "uvpn-main") do={ :error "Environment list already in use" } }
}
:foreach id in=[/container mounts find] do={
    :local source [:tostr [/container mounts get $id src]]
    :if ([:pick $source 0 1] = "/") do={ :set source [:pick $source 1 [:len $source]] }
    :if ($source = $base || [:pick $source 0 ([:len $base] + 1)] = ($base . "/")) do={ :error "Installation folder already mounted" }
}
:local checkVethSlot do={
    :if ([:len [/system script find where name="uvpn-main-veth-change"]] > 0 || [:len [/system scheduler find where name="uvpn-main-veth-change"]] > 0 || [:len [/ip firewall address-list find where list="uvpn-main-veth-request"]] > 0) do={
        :error "A VETH change script, scheduler or request list already exists. Clean installation only."
    }
}
$checkVethSlot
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
:if ([:len [/ip route find where dst-address=$vNet or dst-address="198.18.0.0/16"]] > 0) do={ :error "Service or Fake-IP network already in use" }
:if ([:len [/ip firewall filter find where comment~"^uvpn-main: " or chain="uvpn-main-in" or jump-target="uvpn-main-in"]] > 0 || [:len [/ip firewall nat find where comment~"^uvpn-main: "]] > 0 || [:len [/ip firewall mangle find where comment~"^uvpn-main: "]] > 0) do={ :error "Existing VPN firewall rules" }
:if ([:len [/ip firewall address-list find where list=$clients or list="uvpn-main-management" or comment~"^uvpn-main: "]] > 0 || [:len [/ip address find where comment=$tag]] > 0 || [:len [/routing table find where name~"^uvpn-rc-"]] > 0) do={ :error "Existing VPN lists, addresses or routing tables" }
:if ([:len [/ip route find where comment~"^uvpn-main: "]] > 0 || [:len [/routing rule find where comment~"^uvpn-main: "]] > 0 || [:len [/ip dhcp-server lease find where comment~"^uvpn-main: dhcp-pin"]] > 0) do={ :error "Existing VPN routes, routing rules or pinned DHCP leases" }
:local panelAddresses ""
:local clientNetworks [:toarray ""]
:foreach addressId in=[/ip address find where disabled=no and invalid=no] do={
    :local iface [/ip address get $addressId interface]
    :if ([:len [/interface list member find where list=$lan and interface=$iface and disabled=no]] > 0) do={
        :local cidr [:tostr [/ip address get $addressId address]]
        :local localIp [:pick $cidr 0 [:find $cidr "/"]]
        :set panelAddresses ($panelAddresses . $localIp . ",")
        :local network [/ip address get $addressId network]
        :local prefix [:pick $cidr ([:find $cidr "/"] + 1) [:len $cidr]]
        :set ($clientNetworks->($network . "/" . $prefix)) true
    }
}
:if ([:len $panelAddresses] = 0) do={ :error "No IPv4 address on an interface in the LAN list; panel forwarding cannot be configured" }
:set panelAddresses [:pick $panelAddresses 0 ([:len $panelAddresses] - 1)]
:if ([:len [/ip firewall nat find where chain=dstnat and protocol=tcp and dst-port=19091]] > 0 || [:len [/ip service find where disabled=no and port=19091]] > 0) do={ :error "TCP port 19091 is already in use" }
# Read independent upstream DNS before creating the container.
:local blockedDns (",0.0.0.0," . $vGw . "," . $vIp . ",")
:foreach id in=[/ip address find] do={
    :local address [:tostr [/ip address get $id address]]
    :set blockedDns ($blockedDns . [:pick $address 0 [:find $address "/"]] . ",")
}
:local safeDns do={
    :local ip [:toip $value]
    :if ([:typeof $ip] != "ip") do={ :return false }
    :if ([:pick [:tostr $ip] 0 4] = "127." || $ip in 198.18.0.0/16) do={ :return false }
    :if ([:typeof [:find $blocked ("," . [:tostr $ip] . ",")]] != "nil") do={ :return false }
    :return true
}
:local routerDnsPrimary ""
:foreach kind in={"servers";"dynamic-servers"} do={
    :foreach address in=[/ip dns get $kind] do={
        :local value [:tostr $address]
        :if ([$safeDns value=$value blocked=$blockedDns] = true) do={
            :if ([:typeof [:find ("," . $routerDnsPrimary . ",") ("," . $value . ",")]] = "nil") do={
                :if ([:len $routerDnsPrimary] > 0) do={ :set routerDnsPrimary ($routerDnsPrimary . ",") }
                :set routerDnsPrimary ($routerDnsPrimary . $value)
            }
        }
    }
}
:if ([:len $routerDnsPrimary] = 0) do={ :error "No independent upstream DNS in RouterOS; configure a DNS server outside this router and container" }
:local firstFilter [:pick [/ip firewall filter find where dynamic=no] 0]
:local firstNat [:pick [/ip firewall nat find where dynamic=no] 0]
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
:local serviceAddresses ""
:local aclPath ($base . "/www-ssl-before.json")
:local aclId
:local aclJson ""
:if ([:len [/file find where name=$aclPath]] > 0) do={ :error "Existing www-ssl backup. Inspect the installation folder." }
:if ([:len [/ip service get $restService available-from]] > 0) do={
    :set serviceAddresses [/ip service get $restService available-from]
    :set aclJson [:serialize value=$serviceAddresses to=json options=json.no-string-conversion]
    :local uninstaller [/file find where name=($base . "/04-uninstall.rsc")]
    :if ([:len $uninstaller] != 1 || [:convert [/file get $uninstaller contents] from=raw to=hex transform=sha512] != "0c86d0e03fc4738d23f5bfc3aae12517f95da44e9333686b038702d91330ed9f00735171e2570293727c6521b4143adcd72bad64ec55ceae2d3e58e50eb6f45e") do={
        :error "A matching 04-uninstall.rsc is required to restore the www-ssl address list"
    }
}
:if ([:len [/user find where name="uvpn-main-panel"]] > 0 || [:len [/user group find where name="uvpn-main-rest"]] > 0 || [:len [/certificate find where name="uvpn-main-ca" or name="uvpn-main-rest"]] > 0 || [:len [/file find where name="uvpn-main-ca-export.crt"]] > 0) do={
    :error "Existing REST resources; remove the previous version using its own uninstaller"
}
# The VETH prompt may have taken time. Revalidate the archive before changing RouterOS.
:if ([:len [/disk find where slot=$ramSlot and type="tmpfs" and mount-point=$ramSlot and mounted=yes]] != 1 || [/disk get $ramId mount-point] != $ramSlot || [/file get [find where name=$image] size] != ($tarBytes->$tarName)) do={ :error "RAM disk or TAR changed" }
:if ([/system resource get free-memory] < $stageRam) do={ :error "Insufficient free RAM for extraction" }
# Identify only this release's data. Do not write to an older volume.
/file add name=$marker type=file
/file set [find where name=$marker] contents="uvpnc-0.97b"
:if ([/file get [find where name=$marker] contents] != "uvpnc-0.97b") do={ :error "Cannot write 0.97b installation marker" }
:local vWorkerStage false
:local restOwned false
:onerror installError in={
    # Keep the list outside the container mount. Older removal scripts reject
    # the extra digest key instead of silently clearing a pre-existing ACL.
    :if ([:len $aclJson] > 0) do={
        /file add name=$aclPath type=file
        :set aclId [:pick [/file find where name=$aclPath] 0]
        /file set $aclId contents=$aclJson
        :if ([/file get $aclId contents] != $aclJson) do={ :error "Cannot verify www-ssl backup" }
        /container envs add list=uvpn-main key=UVPNC_WWW_SSL_SHA512 value=[:convert $aclJson from=raw to=hex transform=sha512]
        :put "Saved the disabled www-ssl address list for removal."
    }
    :foreach network,present in=$clientNetworks do={
        /ip firewall address-list add list=$clients address=$network comment=$tag
    }
    /interface veth add name=uvpn-main-veth comment=$tag address=$vCidr gateway=$vGw
    /interface bridge add name=uvpn-main-br protocol-mode=none comment=$tag
    /interface bridge port add bridge=uvpn-main-br interface=uvpn-main-veth comment=$tag
    /ip address add address=$vBridge interface=uvpn-main-br comment=$tag
    /ip firewall filter add chain=forward dst-address=$vIp action=jump jump-target=uvpn-main-in comment=$tag
    :if ([:typeof $firstFilter] = "id") do={ /ip firewall filter move [find where comment=$tag and chain=forward] destination=$firstFilter }
    /ip firewall filter add chain=uvpn-main-in connection-state=established,related action=accept comment=$tag
    /ip firewall filter add chain=uvpn-main-in in-interface-list=$lan dst-address=$vIp protocol=tcp dst-port=9091 connection-state=new connection-nat-state=dstnat action=accept comment=$tag
    /ip firewall filter add chain=uvpn-main-in in-interface-list=$lan src-address-list=$clients protocol=tcp dst-port=9091 action=accept comment=$tag
    /ip firewall filter add chain=uvpn-main-in in-interface-list=$lan src-address-list=$clients protocol=udp dst-port=53 action=accept comment=$tag
    /ip firewall filter add chain=uvpn-main-in in-interface-list=$lan src-address-list=$clients protocol=tcp dst-port=53 action=accept comment=$tag
    /ip firewall filter add chain=uvpn-main-in action=drop comment=$tag
    :foreach localIp in=[:toarray $panelAddresses] do={
        /ip firewall nat add chain=dstnat in-interface-list=$lan dst-address=$localIp protocol=tcp dst-port=19091 action=dst-nat to-addresses=$vIp to-ports=9091 comment=$tag
    }
    /ip firewall nat add chain=srcnat src-address=$vIp out-interface-list=WAN ipsec-policy=out,none action=masquerade comment=$tag
    :if ([:typeof $firstNat] = "id") do={ /ip firewall nat move [find where comment=$tag] destination=$firstNat }
    /container mounts add list=uvpn-main src=("/" . $data) dst=/etc/mihomo
    :local restPassword [:rndstr length=48 from="abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"]
    /certificate add name=uvpn-main-ca common-name=UvpnC-Local-CA key-size=2048 days-valid=3650 key-usage=key-cert-sign,crl-sign
    /certificate sign uvpn-main-ca name=uvpn-main-ca
    # RouterOS publishes signed certificates after the sign command returns.
    :delay 5s
    /certificate add name=uvpn-main-rest common-name=uvpn-main-router.invalid subject-alt-name=DNS:uvpn-main-router.invalid key-size=2048 days-valid=825 key-usage=digital-signature,key-encipherment,tls-server
    /certificate sign uvpn-main-rest ca=uvpn-main-ca name=uvpn-main-rest
    :delay 5s
    /certificate export-certificate uvpn-main-ca type=pem file-name=uvpn-main-ca-export
    :local caFile [/file find where name="uvpn-main-ca-export.crt"]
    :if ([:len $caFile] != 1) do={ :error "REST CA export failed" }
    :local caPem [/file get $caFile contents]
    :if ([:len $caPem] < 100) do={ :error "REST CA export is empty" }
    /file remove $caFile
    /user group add name=uvpn-main-rest policy=read,write,api,rest-api
    /user add name=uvpn-main-panel group=uvpn-main-rest address=($vIp . "/32") password=$restPassword
    /container envs add list=uvpn-main key=MIHOMO_ROUTEROS_REST_PASSWORD value=$restPassword
    /container envs add list=uvpn-main key=MIHOMO_ROUTEROS_REST_CA value=$caPem
    /container envs add list=uvpn-main key=UVPNC_VETH_CIDR value=$vCidr
    /container envs add list=uvpn-main key=UVPNC_VETH_GATEWAY value=$vGw
    :local firstInput [:pick [/ip firewall filter find where dynamic=no and chain=input] 0]
    :if ([:typeof $firstInput] = "id") do={
        /ip firewall filter add chain=input protocol=tcp dst-port=8443 action=drop comment=$tag place-before=$firstInput
    } else={
        /ip firewall filter add chain=input protocol=tcp dst-port=8443 action=drop comment=$tag
    }
    :local restDrop [:pick [/ip firewall filter find where chain=input and comment=$tag and action=drop] 0]
    /ip firewall filter add chain=input in-interface=uvpn-main-br src-address=$vIp dst-address=$vGw protocol=tcp dst-port=8443 action=accept comment=$tag place-before=$restDrop
    /ip firewall filter add chain=input in-interface=uvpn-main-br src-address=$vIp dst-address=$vGw protocol=udp dst-port=53 action=accept comment=$tag place-before=$restDrop
    /ip firewall filter add chain=input in-interface=uvpn-main-br src-address=$vIp dst-address=$vGw protocol=tcp dst-port=53 action=accept comment=$tag place-before=$restDrop
    :if ([$checkRest] != $restService || [:tostr [/ip service get $restService available-from]] != [:tostr $serviceAddresses]) do={ :error "www-ssl changed during installation" }
    /ip service set $restService disabled=no port=8443 certificate=uvpn-main-rest available-from=($vIp . "/32")
    :set restOwned true
    :local newAccess [:tostr [/ip service get $restService available-from]]
    :if ($newAccess != ($vIp . "/32") && $newAccess != $vIp) do={ :error "Cannot restrict REST to container" }
    # Recheck after the interactive prompt and certificate provisioning.
    $checkVethSlot
    :set vWorkerStage true
# RouterOS owns the handoff so the transaction survives a stopped container.
# No command or path is taken from the request. The REST account retains its original rights.
/ip firewall address-list add list=uvpn-main-veth-request address=127.0.0.1 disabled=yes comment="idle"
/system script add name=uvpn-main-veth-change comment="uvpn-main: veth worker" policy=read,write,test,policy,sensitive source={
    :local wSlot [/ip firewall address-list find where list="uvpn-main-veth-request" and address="127.0.0.1" and disabled=yes]
    :if ([:len $wSlot] != 1) do={ :return false }
    :local wNote [:tostr [/ip firewall address-list get $wSlot comment]]
    :if (!($wNote ~ "^(manual|pending|running),")) do={ :return true }
    :if ([/system script job print count-only as-value where script=[:jobname]] > 1) do={ :return false }
    :local wFields [:toarray $wNote]
    :local wToken [:tostr ($wFields->1)]
    :if ([:len $wFields]!=6 || [:len $wToken]!=16 || !($wToken ~ "^[a-f0-9]+\$")) do={ :error "Invalid VETH request" }
    :local wRetry (($wFields->0)="running")
    # A new request must fail before stopping the container if probes cannot run.
    # A running request keeps both address pairs for recovery when fetch is back.
    :if ([/system device-mode get fetch] != true) do={
        :if (!$wRetry && [/ip firewall address-list get $wSlot comment]=$wNote) do={
            /ip firewall address-list set $wSlot comment=("failed," . $wToken . ",fetch")
        }
        :error "VETH requires fetch=yes in device-mode. No network changes made."
    }
    :local wStarted $wRetry
    :local wCode "stale"
    :local wBase "uvpn-main: base"
    :local wOld
    :local wNew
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
    # A reversible transition also handles partial work left by a power loss.
    :local wSwitch do={
        :local wFrom $1
        :local wTo $2
        :local wOldIP ($wFrom->"ip")
        :local wNext ($wTo->"ip")
        :local wRouter ($wTo->"gateway")
        :local wTag "uvpn-main: base"
        :local wId [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
        :if ([:len $wId]!=1) do={ :error "Container ownership changed" }
        :if ([/container get $wId running]) do={ /container stop $wId }
        :local wLimit ([/system resource get uptime]+60s)
        :while ([:len [/container find where name="universal-vpn-core" and stopped=yes]]=0) do={
            :if ([/system resource get uptime]>=$wLimit) do={ :error "Container did not stop" }
            :delay 1s
        }
        :local wIf [/interface veth find where name="uvpn-main-veth" and comment=$wTag]
        :local wLink "uvpn-main-br"
        :if ([:len [/interface bridge port find where bridge="uvpn-main-br" and interface="uvpn-main-veth" and disabled=yes and comment=$wTag]]=1) do={ :set wLink "uvpn-main-veth" }
        :local wBr [/ip address find where interface=$wLink and comment=$wTag]
        :if ([:len $wIf]!=1 || [:len $wBr]!=1) do={ :error "VETH resources changed" }
        :local wNetwork ($wTo->"network")
        /interface veth set $wIf address=($wTo->"cidr") gateway=$wRouter
        /ip address set $wBr address=($wTo->"bridge") network=[:pick $wNetwork 0 [:find $wNetwork "/"]]
        /container envs set [find where list="uvpn-main" and key="UVPNC_VETH_CIDR"] value=($wTo->"cidr")
        /container envs set [find where list="uvpn-main" and key="UVPNC_VETH_GATEWAY"] value=$wRouter
        /ip service set [find where name="www-ssl" and dynamic=no and certificate="uvpn-main-rest"] available-from=($wNext . "/32")
        /user set [find where name="uvpn-main-panel" and group="uvpn-main-rest"] address=($wNext . "/32")
        :foreach wF in=[/ip firewall filter find where comment=$wTag or comment="uvpn-main: routing" or comment~"^uvpn-main: rust clients "] do={
            :local wR [/ip firewall filter get $wF]
            :local wDst [:tostr ($wR->"dst-address")]
            :if (($wR->"chain")="input" && ($wR->"comment")=$wTag && ($wR->"in-interface")=$wLink && ($wR->"action")="accept") do={
                /ip firewall filter set $wF src-address=$wNext dst-address=$wRouter
            } else={
                :if ($wDst=$wOldIP || $wDst=($wOldIP . "/32")) do={ /ip firewall filter set $wF dst-address=$wNext }
                :if ($wDst=("!" . $wOldIP) || $wDst=("!" . $wOldIP . "/32")) do={ /ip firewall filter set $wF dst-address=("!" . $wNext) }
            }
        }
        :foreach wF in=[/ip firewall nat find where comment=$wTag or comment="uvpn-main: routing" or comment~"^uvpn-main: rust clients " or comment~"^uvpn-lab:client:"] do={
            :local wR [/ip firewall nat get $wF]
            :if (($wR->"chain")="srcnat" && ($wR->"comment")=$wTag && ($wR->"action")="masquerade") do={
                /ip firewall nat set $wF src-address=$wNext
            }
            :if (($wR->"chain")="dstnat" && ($wR->"action")="dst-nat" && [:tostr ($wR->"to-addresses")]=$wOldIP) do={
                /ip firewall nat set $wF to-addresses=$wNext
            }
        }
        :foreach wRoute in=[/ip route find where comment="uvpn-main: routing" or comment="uvpn-main: native route" or comment~"^uvpn-main: rust clients " or comment~"^uvpn-lab:client:"] do={
            :local wHop [:tostr [/ip route get $wRoute gateway]]
            :if ($wHop=$wOldIP) do={ /ip route set $wRoute gateway=$wNext }
            :if ($wHop=($wOldIP . "@main")) do={ /ip route set $wRoute gateway=($wNext . "@main") }
        }
        :foreach wRule in=[/routing rule find where table="uvpn-main-direct" and comment="uvpn-main: native return"] do={
            :local wSource [:tostr [/routing rule get $wRule src-address]]
            :if ($wSource=$wOldIP || $wSource=($wOldIP . "/32")) do={ /routing rule set $wRule src-address=($wNext . "/32") }
        }
        /container start $wId
        :return true
    }
    :local wReady do={
        :local wExpected $1
        :local wEndpoint ("http://" . ($wExpected->"ip") . ":9091/api/")
        :local wLimit ([/system resource get uptime]+100s)
        :while ([/system resource get uptime]<$wLimit) do={
            :delay 2s
            :do {
                :local wResp [/tool fetch url=($wEndpoint . "lab/status") src-address=($wExpected->"gateway") output=user as-value idle-timeout=5s]
                :local wState [:deserialize ($wResp->"data") from=json]
                :if (($wState->"status")="ready" && ($wState->"mihomo_count")=1) do={
                    :set wResp [/tool fetch url=($wEndpoint . "native/veth-health") src-address=($wExpected->"gateway") output=user as-value idle-timeout=8s]
                    :set wState [:deserialize ($wResp->"data") from=json options=json.no-string-conversion]
                    :if (($wState->"ok")=true && ($wState->"id")=$2 && ($wState->"cidr")=($wExpected->"cidr") && ($wState->"gateway")=($wExpected->"gateway")) do={ :return true }
                }
            } on-error={}
        }
        :return false
    }
    :local wOwned false
    :onerror wError in={
        :set wOld [$validateVeth cidr=($wFields->4) gw=($wFields->5) shape=true]
        :set wNew [$validateVeth cidr=($wFields->2) gw=($wFields->3) shape=true]
        :if (($wOld->"ok")!=true || ($wNew->"ok")!=true) do={ :error "Invalid VETH pair" }
        :local wOldIP ($wOld->"ip")
        :local wNext ($wNew->"ip")
        :local wId [/container find where interface="uvpn-main-veth"]
        :if ([:len $wId]!=1 || [/container get $wId name]!="universal-vpn-core" || [:tostr [/container get $wId envlists]]!="uvpn-main" || [:tostr [/container get $wId mountlists]]!="uvpn-main") do={ :error "Unexpected container" }
        :if ([:len [/interface bridge find where name="uvpn-main-br" and comment=$wBase]]!=1 || [:len [/interface bridge port find where bridge="uvpn-main-br"]]!=1 || [:len [/interface bridge port find where bridge="uvpn-main-br" and interface="uvpn-main-veth" and comment=$wBase]]!=1) do={ :error "Bridge ownership changed" }
        :local wIf [/interface veth find where name="uvpn-main-veth" and comment=$wBase]
        :local wLink "uvpn-main-br"
        :if ([:len [/interface bridge port find where bridge="uvpn-main-br" and interface="uvpn-main-veth" and disabled=yes and comment=$wBase]]=1) do={ :set wLink "uvpn-main-veth" }
        :local wBr [/ip address find where interface=$wLink and comment=$wBase]
        :local wEnv [/container envs find where list="uvpn-main" and key="UVPNC_VETH_CIDR"]
        :local wGwEnv [/container envs find where list="uvpn-main" and key="UVPNC_VETH_GATEWAY"]
        :if ([:len $wIf]!=1 || [:len $wBr]!=1 || [:len $wEnv]!=1 || [:len $wGwEnv]!=1) do={ :error "Missing VETH resources" }
        :local wRest [/ip service find where name="www-ssl" and dynamic=no and port=8443 and certificate="uvpn-main-rest" and disabled=no]
        :local wUser [/user find where name="uvpn-main-panel" and group="uvpn-main-rest" and disabled=no]
        :if ([:len $wRest]!=1 || [:len $wUser]!=1 || [:len [/certificate find where name="uvpn-main-rest" and common-name="uvpn-main-router.invalid"]]!=1) do={ :error "REST ownership changed" }
        :local wMatch do={
            :if ([:tostr $1]=[:tostr $2]) do={ :return true }
            :if ($4 && [:tostr $1]=[:tostr $3]) do={ :return true }
            :error "Managed address was modified outside the panel"
        }
        $wMatch [/interface veth get $wIf address] ($wOld->"cidr") ($wNew->"cidr") $wRetry
        $wMatch [/interface veth get $wIf gateway] ($wOld->"gateway") ($wNew->"gateway") $wRetry
        $wMatch [/ip address get $wBr address] ($wOld->"bridge") ($wNew->"bridge") $wRetry
        $wMatch [/container envs get $wEnv value] ($wOld->"cidr") ($wNew->"cidr") $wRetry
        $wMatch [/container envs get $wGwEnv value] ($wOld->"gateway") ($wNew->"gateway") $wRetry
        $wMatch [/ip service get $wRest available-from] ($wOldIP . "/32") ($wNext . "/32") $wRetry
        $wMatch [/user get $wUser address] ($wOldIP . "/32") ($wNext . "/32") $wRetry
        :set wOwned true
        :if ($wRetry) do={ :error "Interrupted change" }
        :if (![/container get $wId running]) do={ :error "Container stopped" }
        :set wCode "conflict"
        :local wCheck [$validateVeth cidr=($wNew->"cidr") gw=($wNew->"gateway") oldip=($wOld->"cidr") oldgw=($wOld->"gateway") owned=true]
        :if (($wCheck->"ok")!=true) do={ :error "Address no longer available" }
        :if ([/ip firewall address-list get $wSlot comment]!=$wNote) do={ :error "Stale request" }
        /ip firewall address-list set $wSlot comment=("running," . [:pick $wNote ([:find $wNote ","]+1) [:len $wNote]])
        :set wStarted true
        $wSwitch $wOld $wNew
        :if (![$wReady $wNew $wToken]) do={ :error "No panel/REST confirmation" }
        /ip firewall address-list set $wSlot comment=("applied," . $wToken)
        :log info ("Universal VPN Core VETH applied " . ($wNew->"cidr"))
    } do={
        :if ($wStarted) do={
            :set wCode "recovery"
            :if ($wOwned) do={
                :do {
                    $wSwitch $wNew $wOld
                    :if ([$wReady $wOld $wToken]) do={ :set wCode "rollback" }
                } on-error={}
            }
        }
        /ip firewall address-list set $wSlot comment=("failed," . $wToken . "," . $wCode)
        :log error ("Universal VPN Core VETH " . $wCode . ": " . $wError)
    }
}
:if ([/system device-mode get scheduler]) do={
    /system scheduler add name=uvpn-main-veth-change comment="uvpn-main: veth worker" interval=10s start-time=startup on-event=uvpn-main-veth-change policy=read,write,test,policy,sensitive
} else={
    :put "Scheduler disabled. Confirm VETH requests in the RouterOS terminal with /system script run uvpn-main-veth-change"
}
    /container add name=universal-vpn-core file=$image interface=uvpn-main-veth root-dir=$root layer-dir=($base . "/layers") mountlists=uvpn-main envlists=uvpn-main dns=$routerDnsPrimary memory-high=unlimited memory-max=unlimited logging=yes start-on-boot=no
} do={
    :if ([:len [/container find where name="universal-vpn-core"]] = 0) do={
        :if ($vWorkerStage) do={
            :foreach id in=[/system scheduler find where name="uvpn-main-veth-change" and comment="uvpn-main: veth worker"] do={ /system scheduler remove $id }
            :foreach id in=[/system script find where name="uvpn-main-veth-change" and comment="uvpn-main: veth worker"] do={ /system script remove $id }
            :foreach id in=[/ip firewall address-list find where list="uvpn-main-veth-request" and address="127.0.0.1" and disabled=yes and comment="idle"] do={ /ip firewall address-list remove $id }
        }
        :if ($restOwned) do={
            /ip service set $restService disabled=yes port=443 certificate=none available-from=$serviceAddresses
            :if ([:tostr [/ip service get $restService available-from]] != [:tostr $serviceAddresses]) do={ :error "Check www-ssl recovery. Backup retained." }
        }
        :if ([:typeof $aclId] = "id") do={
            :if ([/file get $aclId name] = $aclPath) do={ /file remove $aclId }
        }
        :foreach id in=[/user find where name="uvpn-main-panel" and group="uvpn-main-rest"] do={ /user remove $id }
        :if ([:len [/user find where group="uvpn-main-rest"]] = 0) do={
            :foreach id in=[/user group find where name="uvpn-main-rest"] do={ /user group remove $id }
        }
        :foreach id in=[/certificate find where name="uvpn-main-rest" and common-name="uvpn-main-router.invalid"] do={ /certificate remove $id }
        :foreach id in=[/certificate find where name="uvpn-main-ca" and common-name="UvpnC-Local-CA"] do={ /certificate remove $id }
        :foreach id in=[/file find where name="uvpn-main-ca-export.crt"] do={ /file remove $id }
        :foreach id in=[/container mounts find where list="uvpn-main"] do={ /container mounts remove $id }
        :foreach id in=[/container envs find where list="uvpn-main"] do={ /container envs remove $id }
        :foreach id in=[/ip firewall address-list find where list=$clients and comment=$tag] do={ /ip firewall address-list remove $id }
        :foreach id in=[/ip firewall nat find where comment=$tag] do={ /ip firewall nat remove $id }
        :foreach id in=[/ip firewall filter find where comment=$tag] do={ /ip firewall filter remove $id }
        :foreach id in=[/ip address find where comment=$tag] do={ /ip address remove $id }
        :foreach id in=[/interface bridge port find where bridge="uvpn-main-br" and interface="uvpn-main-veth" and comment=$tag] do={ /interface bridge port remove $id }
        :foreach id in=[/interface bridge find where name="uvpn-main-br" and comment=$tag] do={ /interface bridge remove $id }
        :foreach id in=[/interface veth find where name="uvpn-main-veth" and comment=$tag] do={ /interface veth remove $id }
        :if ([:len [/file find where name=$root or name=$data]] = 0) do={
            :foreach id in=[/file find where name=$marker] do={ /file remove $id }
        }
    }
    :error ("installation failed: " . $installError)
}
:put ("Image: " . $image . ". Storage: " . $base . ". Waiting for container extraction...")
:local deadline ([/system resource get uptime] + 15m)
:local instance [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
:if ([:len $instance] != 1) do={ :error "Installed container entry not found" }
:while ([:len [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and stopped=yes]] != 1) do={
    :if ([:len [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]] != 1) do={
        :error "Container entry disappeared during extraction"
    }
    :if ([/system resource get uptime] >= $deadline) do={
        :error "Container did not reach S (stopped) within 15 minutes; check /container print detail and the container log"
    }
    :delay 2s
}
# Verify the extracted OCI configuration before allowing any start.
:if ([/container get $instance image-id] != $digest) do={
    :error "Wrong image. Do not start. Remove this installation and use the exact 0.97b TAR for this architecture from this release."
}
# Only release this installation's temporary storage after extraction and verification.
:if ([$releaseRam owned=$ramId slotName=$ramSlot tarName=$tarName] != true) do={ :error "RAM disk still in use. Inspect uvpn097ram." }
:if ($upx && $base = $internal && [/system resource get free-hdd-space] < 16777216) do={
    :error "Less than 16 MiB free on internal storage. Container remains stopped. Use external storage."
}
/container set $instance start-on-boot=yes
:put "Image verified. Next: /container start [find where name=\"universal-vpn-core\" and interface=\"uvpn-main-veth\"]"
:foreach localIp in=[:toarray $panelAddresses] do={ :put ("Panel from LAN: http://" . $localIp . ":19091/") }
:put ("After starting the container: /import file-name=\"" . $base . "/02-enable-routing.rsc\"")
}
