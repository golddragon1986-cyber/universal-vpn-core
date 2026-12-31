{
# Universal VPN Core. This installer must use its matching release and scripts.
# One-shot overrides. Omit either to select it in the terminal.
:global uvpn0971Package
:global uvpn0971Disk
:local variant [:tostr $uvpn0971Package]
:local diskChoice [:tostr $uvpn0971Disk]
:set uvpn0971Package
:set uvpn0971Disk
:if ([:len $variant] > 0 && $variant != "plain" && $variant != "upx") do={ :error "Choose plain or upx" }
:local tag "v0.971b"
:local api "https://api.github.com/repos/golddragon1986-cyber/universal-vpn-core/releases"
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
:local pfValid do={
    :if ([:typeof $1]!="array" || [:len $1]!=7) do={ :error "Invalid installation profile" }
    :foreach n in=$1 do={
        :local text [:tostr $n]
        :if ([:len $text]>31 || !($text~"^[a-zA-Z][a-zA-Z0-9._-]*\$") || ($text~"^(uvpn-guard-|uvpn-rc-)") || ($text~"^(none|all|true|false|yes|no|uvpn-main-management|uvpn-main-veth-request|uvpn-check-ram|uvpn-previous|uvpn-upgrade)\$")) do={ :error "Invalid name. Start with a letter, use 1-31 letters, digits, dot, dash or underscore" }
    }
    :if (($1->1)=($1->2) || [:convert ($1->6) transform=lc]="admin") do={ :error "Check bridge, VETH or REST username" }
    :return true
}
# Names are one-shot overrides. Keep them out of imported profiles and backups.
:global uvpnProfileNoPrompt
:global uvpnVethNoPrompt
:local pfSilent ($uvpnProfileNoPrompt=true || $uvpnVethNoPrompt=true)
:set uvpnProfileNoPrompt
:local pfAsk do={
    :local result [:tostr $1]
    :if ([:len $result]=0 && !$4) do={
        :onerror promptError in={
            :set result [:terminal/ask ($2 . " [Enter=" . $3 . ", 0 cancels]: ")]
        } do={ :error "Use an interactive terminal or set uvpnProfileNoPrompt=true" }
        :if ([:typeof $result]!="str") do={ :error "Set uvpnProfileNoPrompt=true for unattended setup" }
        :if ($result="0") do={ :error "Installation cancelled" }
    }
    :if ([:len $result]=0) do={ :return $3 }
    :return $result
}
:global uvpnContainerName
:local pfVal0 [:tostr $uvpnContainerName]
:set uvpnContainerName
:global uvpnVethName
:local pfVal1 [:tostr $uvpnVethName]
:set uvpnVethName
:global uvpnBridgeName
:local pfVal2 [:tostr $uvpnBridgeName]
:set uvpnBridgeName
:global uvpnMountList
:local pfVal3 [:tostr $uvpnMountList]
:set uvpnMountList
:global uvpnEnvList
:local pfVal4 [:tostr $uvpnEnvList]
:set uvpnEnvList
:global uvpnAddressList
:local pfVal5 [:tostr $uvpnAddressList]
:set uvpnAddressList
:global uvpnRestUser
:local pfVal6 [:tostr $uvpnRestUser]
:set uvpnRestUser
:local pf [:toarray ""]
:set pf ($pf,[$pfAsk $pfVal0 "Container" "universal-vpn-core" $pfSilent])
:set pf ($pf,[$pfAsk $pfVal1 "VETH" "uvpn-main-veth" $pfSilent])
:set pf ($pf,[$pfAsk $pfVal2 "Bridge" "uvpn-main-br" $pfSilent])
:set pf ($pf,[$pfAsk $pfVal3 "Mount list" "uvpn-main" $pfSilent])
:set pf ($pf,[$pfAsk $pfVal4 "Environment list" "uvpn-main" $pfSilent])
:set pf ($pf,[$pfAsk $pfVal5 "LAN client address list" "uvpn-main-lan" $pfSilent])
:set pf ($pf,[$pfAsk $pfVal6 "REST user" "uvpn-main-panel" $pfSilent])
:local pfChecked [$pfValid $pf]
:if ([:len [/container envs find where key="UVPNC_INSTALL_PROFILE"]]>0) do={ :error "Another UvpnC installation profile exists" }
:if ([:len [/container find where name=($pf->0) or interface=($pf->1)]] > 0 || [:len [/interface find where name=($pf->1) or name=($pf->2)]] > 0 || [:len [/container mounts find where list=($pf->3)]] > 0 || [:len [/container envs find where list=($pf->4)]] > 0) do={
    :error "Clean installation only. Back up the current version and use its own uninstaller first."
}
:local ramSlot "uvpn0971ram"
:local plain ("universal-vpn-core-" . $model . ".tar")
:local packed ("universal-vpn-core-" . $model . "-upx.tar")
:local ramBytes {"universal-vpn-core-386-upx.tar"=268435456;"universal-vpn-core-386.tar"=201326592;"universal-vpn-core-amd64-upx.tar"=268435456;"universal-vpn-core-amd64.tar"=201326592;"universal-vpn-core-arm64-upx.tar"=125829120;"universal-vpn-core-arm64.tar"=62914560;"universal-vpn-core-armv7-upx.tar"=104857600;"universal-vpn-core-armv7.tar"=50331648}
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
        } do={ :error "No interactive terminal. Set uvpn0971Package and uvpn0971Disk before import." }
        # Enter returns an empty string. A missing terminal returns nil.
        :if ([:typeof $reply] != "str") do={ :error "No interactive terminal. Set uvpn0971Package and uvpn0971Disk before import." }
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
        :put "Disk minimum is for installation. Leave extra space for subscriptions, GeoDAT and logs."
        :if ($pcModel) do={
            :put "Provisional x86 thresholds. The TAR is staged in RAM."
        } else={
            :put "Free RAM = 0.81b peak + 20%, rounded up to 4 MiB steps."
            :put "In those tests Full staged the TAR on disk, UPX in RAM."
        }
        :put ("1. Full (uncompressed) - " . ($fullBytes / 1048576) . " MiB disk, " . ($fullRam / 1048576) . " MiB free RAM")
        :if (!$pcModel) do={ :put ("   Previous RAM peak: " . $fullPeak . " MiB") }
        :put ("2. UPX (compressed) - " . ($upxBytes / 1048576) . " MiB disk, " . ($upxRam / 1048576) . " MiB free RAM")
        :if (!$pcModel) do={ :put ("   Previous RAM peak: " . $upxPeak . " MiB") }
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
:if ([:len [/disk find where slot=$ramSlot or mount-point=$ramSlot]] > 0 || [:len [/file find where name=$ramSlot]] > 0) do={ :error "uvpn0971ram already exists. Check its owner before retrying." }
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
        :local vB ($pf->2)
        :local vTag "uvpn-main: base"
        :if ($owned && [:len [/interface bridge port find where bridge=($pf->2) and interface=($pf->1) and disabled=yes and comment=$vTag]]=1) do={ :set vB ($pf->1) }
        :local vOld ""
        :local vNet ""
        :local vBridge ""
        :local vSeen false
        :set vWhy "Conflicting or changed VETH address"
        :foreach vId in=[/interface veth find] do={
            :local vR [/interface veth get $vId]
            :local vList ($vR->"address")
            :if ($owned && ($vR->"name")=($pf->1)) do={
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
        :foreach vId in=[/ip firewall address-list find where list=($pf->5) or list="uvpn-main-management" or comment~"^uvpn-main: rust clients "] do={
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
:local vRequest [:tostr $uvpnVethAddress]
:local vRequestedGw [:tostr $uvpnVethGateway]
:local vQuiet ($uvpnVethNoPrompt = true)
:set uvpnVethAddress
:set uvpnVethGateway
:set uvpnVethNoPrompt
:set vRequest [$pfAsk $vRequest "Container IPv4/prefix" "172.31.41.2/24" $pfSilent]
:set vRequestedGw [$pfAsk $vRequestedGw "Router IPv4 (empty selects automatically)" "" $pfSilent]
:local vResult [$validateVeth pf=$pf cidr=$vRequest gw=$vRequestedGw owned=false]
:while (($vResult->"ok") != true) do={
    :put ("VETH: " . ($vResult->"error") . ". Choose another container address.")
    :if ($vQuiet) do={ :error "Set uvpnVethAddress and optionally uvpnVethGateway before import" }
    :onerror vInputError in={
        :set vRequest [:terminal/ask "New container IPv4/prefix (e.g. 10.77.88.2/24, empty cancels): "]
    } do={ :error "No interactive terminal. Set uvpnVethAddress and import again." }
    :if ([:len [:tostr $vRequest]] = 0) do={ :error "VETH setup cancelled" }
    :set vRequestedGw [:terminal/ask "Router IPv4 in this subnet (Enter for automatic gateway): "]
    :set vResult [$validateVeth pf=$pf cidr=$vRequest gw=$vRequestedGw owned=false]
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

# Use GitHub's asset API. Direct browser links can exceed the redirect limit.
:local metadata
:do {
    :local response [/tool fetch url=($api . "/tags/" . $tag) output=user as-value check-certificate=yes]
    :set metadata [:deserialize ($response->"data") from=json options=json.no-string-conversion]
} on-error={ :error "Could not read the v0.971b release from GitHub" }
:if (($metadata->"tag_name") != $tag || ($metadata->"draft") = true) do={ :error "Unexpected release" }
:local files {$image}
# Pin the GitHub asset digests to this build. Check sizes on disk separately.
:local expectedHashes {"universal-vpn-core-386-upx.tar"="sha256:15fc7cbe3bafc5670d1897dd33cef30e1c5a94cdb9f58d8fbea38d85e782dfd6";"universal-vpn-core-386.tar"="sha256:2322340240c145db5cc9c3ad3df09db71eef977e90a519403174e67abedd0d1f";"universal-vpn-core-amd64-upx.tar"="sha256:30e9a1b0bb3a6dacb38c013321b58021548879766e5776363de7a80e32b95639";"universal-vpn-core-amd64.tar"="sha256:b285ecfdb455696504a2cde2ec43c717d8ba359911ec10ab2ffa613625b09c90";"universal-vpn-core-arm64-upx.tar"="sha256:b5eff447c69bcea240d46204d942122f1ef5af99a00160392f0d3467b99e9b22";"universal-vpn-core-arm64.tar"="sha256:810385594690f3549bcabe94916084392778507d50973d9e154b98420132575c";"universal-vpn-core-armv7-upx.tar"="sha256:c0f595771b23a37d312fba9fbe9d4fa2f6b59d1f0c04641ff3e9e022c353efa1";"universal-vpn-core-armv7.tar"="sha256:a4a394b06b42a436fda3a8af8de06ec7915a044d09f751410f304c23e1b04a5b"}
:local sizes {"universal-vpn-core-386-upx.tar"=23296000;"universal-vpn-core-386.tar"=30341120;"universal-vpn-core-amd64-upx.tar"=24903680;"universal-vpn-core-amd64.tar"=32000000;"universal-vpn-core-arm64-upx.tar"=22087680;"universal-vpn-core-arm64.tar"=30197760;"universal-vpn-core-armv7-upx.tar"=20541440;"universal-vpn-core-armv7.tar"=29460480}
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
:local stepRoot "https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.971b/version/0.971b/universal-vpn/"
:local stepBytes {"01-install.rsc"=40040;"02-enable-routing.rsc"=40866;"03-disable-routing.rsc"=14215;"04-uninstall.rsc"=29166;"05-profile.rsc"=52076}
:local stepHashes {"01-install.rsc"="b49ab5338705c9378f6b26fdeaa045feb33450df6c36a7341a29a55bef0d0b027bd8d0ff246794b32a3a04b60e0ed75ca5c048e6f632c32bb3c8bf36f6fed104";"02-enable-routing.rsc"="d02337447d14f09e970c5f4306f7c4fe1dd006fd88a42d2155cbcec141d6b4060112e8bed21ea5a62189cce343bd66f48d2dbfd2b0ef866f4535270b8323d9c2";"03-disable-routing.rsc"="c19a3c9a7f932b5589338482833932b8fc785f86bd8555172af7475da5d37c90b0101d96f156c923798bb608ea038b41de5566d022ffc65e9fd0e176e26c9e97";"04-uninstall.rsc"="601da0818a0760eaf8469f4a94669d03f580700d276272844e6f20954c1872925e9c312b327d6ff894a4f0a3ae4d23719408124b578ed715010ae65e6c4d5e37";"05-profile.rsc"="2181bc7d1641d5b121dcb8f91355bb1ddaa2d3f8dc0bb3a5671279da34776f6fee73935f948d0360032e9cb575b10b4fdd880844cef09b84ec57bd31d2a962d9"}
:local ramId
:local releaseRam do={
    :if ([:typeof $owned] != "id") do={ :return false }
    :local found [/disk find where slot=$slotName and type="tmpfs"]
    :if ([:len $found] = 0) do={ :return false }
    :if ([:len $found] != 1 || [:pick $found 0] != $owned) do={ :error "RAM disk identity changed; not removing it" }
    :if ([/disk get $owned mount-point] != $slotName) do={ :error "RAM disk mount changed; not removing it" }
    :if ([:len [/container find where extracting=yes]] > 0) do={
        :put "Extraction still in progress. Retained uvpn0971ram."
        :return false
    }
    :foreach item in=[/file find where name~"^uvpn0971ram/"] do={
        :if ([/file get $item name] != ($slotName . "/" . $tarName)) do={ :error "Unexpected files. Retained uvpn0971ram." }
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
    :local tarLimit 33554432
    :if ($pcModel) do={
        :set tarLimit 67108864
        /disk add type=tmpfs slot=$ramSlot tmpfs-max-size=64M smb-sharing=no media-sharing=no
    } else={
        /disk add type=tmpfs slot=$ramSlot tmpfs-max-size=48M smb-sharing=no media-sharing=no
    }
    :set ramId [:pick [/disk find where slot=$ramSlot and type="tmpfs"] 0]
    :if ([:typeof $ramId] != "id") do={ :error "Cannot identify RAM disk" }
    :local deadline ([/system resource get uptime] + 10s)
    :while ([:len [/file find where name=$ramSlot and type="disk"]] = 0 && [/system resource get uptime] < $deadline) do={ :delay 250ms }
    :if ([/disk get $ramId mount-point] != $ramSlot || [:len [/file find where name=$ramSlot and type="disk"]] != 1) do={ :error "RAM disk not mounted" }
    :local archive ($ramSlot . "/" . $image)
    :if (($sizes->$image) > $tarLimit) do={ :error "Unexpected TAR size" }
    :put ("Downloading " . $image . " to RAM")
    /tool fetch url=($api . "/assets/" . ($ids->$image)) http-header-field="Accept: application/octet-stream" dst-path=$archive check-certificate=yes
    :if ([/file get [find where name=$archive] size] != ($sizes->$image)) do={ :error "Incomplete TAR" }
    $checkTarget $diskChoice ($diskIds->$diskChoice) $required $target
    /file add name=$target type=directory
    :local setupFile ($target . "/01-install.rsc")
    :foreach key in={"02-enable-routing.rsc";"03-disable-routing.rsc";"04-uninstall.rsc";"05-profile.rsc";"01-install.rsc"} do={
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
    :set uvpnContainerName ($pf->0)
    :set uvpnVethName ($pf->1)
    :set uvpnBridgeName ($pf->2)
    :set uvpnMountList ($pf->3)
    :set uvpnEnvList ($pf->4)
    :set uvpnAddressList ($pf->5)
    :set uvpnRestUser ($pf->6)
    :set uvpnProfileNoPrompt true
    /import file-name=$setupFile
} do={
    :set uvpnContainerName
    :set uvpnVethName
    :set uvpnBridgeName
    :set uvpnMountList
    :set uvpnEnvList
    :set uvpnAddressList
    :set uvpnRestUser
    :set uvpnProfileNoPrompt
    :set uvpnVethAddress
    :set uvpnVethGateway
    :set uvpnVethNoPrompt
    :do { $releaseRam owned=$ramId slotName=$ramSlot tarName=$image } on-error={ :put "Check uvpn0971ram before retrying." }
    :error ("Setup failed: " . $setupError)
}
:if ([:len [/disk find where slot=$ramSlot and type="tmpfs"]] > 0) do={ :error "RAM disk not released. Check uvpn0971ram." }
:local instance [/container find where name=($pf->0) and interface=($pf->1)]
:if ([:len $instance] != 1 || [/container get $instance start-on-boot] != true) do={ :error "Image verification did not complete" }
/container start $instance
/import file-name=($target . "/02-enable-routing.rsc")
:put ("Universal VPN Core " . $tag . " installed in " . $target)
:foreach rule in=[/ip firewall nat find where comment="uvpn-main: base" and chain=dstnat and protocol=tcp and dst-port=19091] do={
    :put ("Panel from LAN: http://" . [/ip firewall nat get $rule dst-address] . ":19091/")
}
}
