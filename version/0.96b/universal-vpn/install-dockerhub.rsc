{
# Universal VPN Core. Docker Hub. Fresh installation only. No local image archive.
:global uvpn096Package
:global uvpn096Disk
:local variant [:tostr $uvpn096Package]
:local diskChoice [:tostr $uvpn096Disk]
:set uvpn096Package
:set uvpn096Disk
:if ([:len $variant] > 0 && $variant != "plain" && $variant != "upx") do={ :error "Choose plain or upx" }
:local hubRelease "v0.96b"
:local arch [/system resource get architecture-name]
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
:if ([:len [/container find where name="universal-vpn-core" or interface="uvpn-main-veth"]] > 0 || [:len [/interface find where name="uvpn-main-veth" or name="uvpn-main-br"]] > 0 || [:len [/container mounts find where list="uvpn-main"]] > 0 || [:len [/container envs find where list="uvpn-main"]] > 0) do={
  :error "Clean installation only. Back up the current version and use its own uninstaller first."
}
:local plain $model
:local packed ($model . "-upx")
:local ramBytes {"386-upx"=268435456;"386"=201326592;"amd64-upx"=268435456;"amd64"=201326592;"arm64-upx"=125829120;"arm64"=62914560;"armv7-upx"=104857600;"armv7"=50331648}
:local fullRam ($ramBytes->$plain)
:local upxRam ($ramBytes->$packed)
:local internal "universal-vpn"
:if ([:len [/file find where name="flash"]] > 0) do={ :set internal "flash/universal-vpn" }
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
  :foreach suffix in={"01-install.rsc";"rootfs";"data";"universal-vpn.install-marker"} do={
    :if ([:len [/file find where name=($folder . "/" . $suffix)]] > 0) do={ :error ("Existing installation files in " . $folder . ". Clean installation only.") }
  }
}
:local hubCheck do={
  :local registry [:tostr [/container config get registry-url]]
  :if ([:len $registry] > 0 && $registry != "https://registry-1.docker.io" && $registry != "https://registry-1.docker.io/") do={
    :error "A different registry is configured. Keep it and use the GitHub installer, or select Docker Hub first."
  }
  :if ([:len $registry] = 0 && ([:len [/container config get username]] > 0 || [:len [/container config get password]] > 0)) do={ :error "Empty registry URL with saved credentials. Check /container config first." }
  :if ([:len [/container find where extracting=yes]] > 0) do={ :error "Another container is extracting" }
  :foreach job in=[/container find] do={
    :if ([/container get $job "downloading/extracting"] = true) do={ :error "Another image download is active" }
  }
  :if ([:len [/disk find where slot="uvpn096hub" or mount-point="uvpn096hub"]] > 0 || [:len [/file find where name="uvpn096hub"]] > 0) do={ :error "uvpn096hub already exists. Do not remove an unrelated disk." }
}
$hubCheck
:local askNumber do={
  :local reply ""
  :while (true) do={
    :onerror inputError in={
      :set reply [:terminal/ask $1]
    } do={ :error "No interactive terminal. Set uvpn096Package and uvpn096Disk before import." }
    :if ([:typeof $reply] != "str") do={ :error "No interactive terminal. Set uvpn096Package and uvpn096Disk before import." }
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
:local target ""
:while ([:len $target] = 0) do={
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
    :put ("Universal VPN Core " . $hubRelease . " | " . $model)
    :put "Disk minimum is for installation. Leave extra space for subscriptions, GeoDAT and logs."
    :put "Docker Hub: temporary layer in RAM. The panel and data stay on disk."
    :put ("1. Full (uncompressed) - " . ($fullBytes / 1048576) . " MiB disk, " . ($fullRam / 1048576) . " MiB free RAM")
    :put ("2. UPX (compressed) - " . ($upxBytes / 1048576) . " MiB disk, " . ($upxRam / 1048576) . " MiB free RAM")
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
:local hubTag ("0.96b-" . $model)
:local upx ($variant = "upx")
:if ($upx) do={ :set hubTag ($hubTag . "-upx") }
:local digests {"0.96b-386"="3059ff48cbbd04401276839d2feaa780bc334e4c56b81926fd8d32a63b5ec4c1";"0.96b-386-upx"="4d7dc5004c6079767e2a46d3dac7539e12a40f883c1345e17012610a6f123093";"0.96b-amd64"="6285227852f256b27f1be3e94a83736ea4d3ad05800748f38d70b0d44bf4e4cd";"0.96b-amd64-upx"="a2a88d2e20698177fd5f7edaabb3e4fe67a0760f87f612b31fd45242f80f2a1f";"0.96b-arm64"="6f052ae7fa4266447d8740e4f5a5a644b7c23b7dbf52d6feda26aa44761798c8";"0.96b-arm64-upx"="ba178ad74a444b5de08cb1f25ff3a826e4b3b4ec3a4f9fa99a7f5a0b59fe56b3";"0.96b-armv7"="38414f3ff5f69cc1868c9b482512c29c18529cff179df544ec7fb8ea0a607e14";"0.96b-armv7-upx"="c0fd4eb2d4ed511821cddce015830987c36b46940d066eef2e7437c81ccfa8a7"}
:local digest ($digests->$hubTag)
:if ([:len $digest] != 64) do={ :error "Unknown Docker Hub image" }
:local image ("golddragon86/universal-vpn-core:" . $hubTag)
:local base $target
:local lan "LAN"
:local clients "uvpn-main-lan"
:local tag "uvpn-main: base"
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
:local ugPresent ([:len [/tool netwatch find where name="uvpn-guard" or comment~"^uvpn-guard/"]]>0 || [:len [/ip firewall address-list find where list~"^uvpn-guard-"]]>0)
:if ([:len [/ip firewall raw find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0 || [:len [/ip firewall filter find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0 || [:len [/ip firewall nat find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0 || [:len [/ip firewall mangle find where comment~"^uvpn-guard/" or chain~"^uvpn-guard-" or jump-target~"^uvpn-guard-"]]>0) do={:set ugPresent true}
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
}
:if ([:len [/user find where name="uvpn-main-panel"]] > 0 || [:len [/user group find where name="uvpn-main-rest"]] > 0 || [:len [/certificate find where name="uvpn-main-ca" or name="uvpn-main-rest"]] > 0 || [:len [/file find where name="uvpn-main-ca-export.crt"]] > 0) do={
  :error "Existing REST resources; remove the previous version using its own uninstaller"
}
:local hubDiscard do={
  :if ([:typeof $cid] = "id") do={
    :local actual [:tostr [/container get $cid root-dir]]
    :if ([/container get $cid name] != "universal-vpn-core" || [:tostr [/container get $cid interface]] != "uvpn-main-veth" || ($actual != $path && $actual != ("/" . $path))) do={ :error "Container identity changed" }
    :if ([/container get $cid stopped] != true && [/container get $cid "download/extract failed"] != true) do={ :error "Pull still active" }
    /container remove $cid
    :delay 1s
  }
  :if ([:typeof $vid] = "id" && [:len [/container find where interface="uvpn-main-veth"]] = 0) do={
    :if ([/interface veth get $vid name] = "uvpn-main-veth" && [/interface veth get $vid comment] = "uvpn-main: base") do={ /interface veth remove $vid }
  }
}
:local stepRoot "https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.96b/version/0.96b/universal-vpn/"
:local stepBytes {"02-enable-routing.rsc"=36149;"03-disable-routing.rsc"=13281;"04-uninstall.rsc"=28299}
:local stepHashes {"02-enable-routing.rsc"="a86a308eebabb3f0bd471292f52320fa7197f8b8c005257188ad7546e4ffe5d1c6bad6b755ac22a9a8a3690274a5ca6094406385b8b2d4a79fec22b18095ea5b";"03-disable-routing.rsc"="b082ca0fae0717a2135dda533d95ebf94e415aa4bb0b7395fe5cdadaf75a828001f354050106ab3a104a330b1c9e3466794427e77836020baf489d095161ee38";"04-uninstall.rsc"="f8cc741f5ee105e3dc8fc368b4970d9e72ef1c47b11114dd27e0db5269faf10841110bb576e5bfdaef84e89db090c16313853e2470c01ffcd9c0ab4b3cdd2088"}
:local stepData [:toarray ""]
:local steps {"04-uninstall.rsc";"03-disable-routing.rsc";"02-enable-routing.rsc"}
:put ("Docker Hub | " . $image . " | " . $base)
:foreach fileName in=$steps do={
  :local content
  :do {
    :local reply [/tool fetch url=($stepRoot . $fileName) check-certificate=yes output=user as-value]
    :set content ($reply->"data")
  } on-error={ :error ("Cannot fetch installation step from GitHub: " . $fileName) }
  :if ([:len $content] != ($stepBytes->$fileName) || [:convert $content from=raw to=hex transform=sha512] != ($stepHashes->$fileName)) do={ :error ("Invalid installation step: " . $fileName) }
  :set ($stepData->$fileName) $content
}
$checkTarget $diskChoice ($diskIds->$diskChoice) $required $target
:if ([/system resource get free-memory] < $downloadRam) do={ :error "Insufficient free RAM for Docker Hub" }
$hubCheck
$checkVethSlot
:if ([:len [/interface find where name="uvpn-main-veth" or name="uvpn-main-br"]] > 0 || [:len [/container find where name="universal-vpn-core" or interface="uvpn-main-veth"]] > 0) do={ :error "Container or VETH appeared during setup" }
:local hubVeth
:local instance
:local hubDir
:local hubTemporary false
:local hubDisk
:local hubPriorTmp [:tostr [/container config get tmpdir]]
:if ($hubPriorTmp = "/uvpn096hub" || $hubPriorTmp = "uvpn096hub") do={ :error "Existing tmpdir points to uvpn096hub" }
:local hubRestore do={
  :if ($changed && [/container config get registry-url] = "https://registry-1.docker.io") do={ /container config set registry-url="" }
  :if ([:typeof $owned] != "id") do={ :return true }
  :local tmp [:tostr [/container config get tmpdir]]
  :if ($tmp = "/uvpn096hub" || $tmp = "uvpn096hub") do={
    /container config set tmpdir=$prior
    :if ([:tostr [/container config get tmpdir]] != $prior) do={ :error "Check restored tmpdir" }
  }
  :local found [/disk find where slot="uvpn096hub" and type="tmpfs" and mount-point="uvpn096hub"]
  :if ([:len $found] != 1 || [:pick $found 0] != $owned) do={ :error "RAM disk identity changed" }
  :foreach job in=[/container find] do={
    :if ([/container get $job "downloading/extracting"] = true) do={ :error "Download in progress. Retained uvpn096hub." }
  }
  :if ([:len [/file find where name~"^uvpn096hub/"]] > 0) do={ :error "Unexpected files. Retained uvpn096hub." }
  :do { /disk remove $owned } on-error={ :delay 1s }
  :delay 1s
  :if ([:len [/disk find where slot="uvpn096hub"]] > 0) do={ :error "RAM disk not released. Check uvpn096hub." }
}
:onerror pullProblem in={
  /file add name=$base type=directory
  :set hubDir [:pick [/file find where name=$base and type="directory"] 0]
  :if ([:typeof $hubDir] != "id") do={ :error "Cannot verify installation folder" }
  /interface veth add name=uvpn-main-veth comment=$tag address=$vCidr gateway=$vGw
  :set hubVeth [:pick [/interface veth find where name="uvpn-main-veth" and comment=$tag] 0]
  :if ([:typeof $hubVeth] != "id") do={ :error "VETH unavailable" }
  :put ("Pulling " . $image . " from Docker Hub. Check the container log for progress.")
  $hubCheck
  :if ([:tostr [/container config get tmpdir]] != $hubPriorTmp) do={ :error "Temporary directory changed" }
  /disk add type=tmpfs slot=uvpn096hub tmpfs-max-size=67108864 smb-sharing=no media-sharing=no
  :set hubDisk [:pick [/disk find where slot="uvpn096hub" and type="tmpfs"] 0]
  :if ([:typeof $hubDisk] != "id") do={ :error "Cannot identify RAM disk" }
  :local mountEnd ([/system resource get uptime] + 10s)
  :while ([:len [/file find where name="uvpn096hub" and type="disk"]] = 0 && [/system resource get uptime] < $mountEnd) do={ :delay 250ms }
  :if ([/disk get $hubDisk mount-point] != "uvpn096hub" || [/disk get $hubDisk mounted] != true) do={ :error "RAM disk not mounted" }
  /container config set tmpdir=uvpn096hub
  :local currentTmp [:tostr [/container config get tmpdir]]
  :if ($currentTmp != "/uvpn096hub" && $currentTmp != "uvpn096hub") do={ :error "Cannot redirect Docker Hub layer to RAM" }
  :if ([:len [/container config get registry-url]] = 0) do={
    :set hubTemporary true
    /container config set registry-url="https://registry-1.docker.io"
  }
  /container add name=universal-vpn-core remote-image=$image check-certificate=yes interface=uvpn-main-veth root-dir=$root layer-dir=($base . "/layers") dns=$routerDnsPrimary memory-high=unlimited memory-max=unlimited logging=yes start-on-boot=no
  :set instance [:pick [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"] 0]
  :if ([:typeof $instance] != "id") do={ :error "Missing Docker Hub container" }
  :local deadline ([/system resource get uptime] + 15m)
  :while ([/container get $instance stopped] != true) do={
    :if ([/container get $instance "download/extract failed"] = true) do={ :error "Download failed. Check Docker Hub connectivity and rate limits in the container log." }
    :if ([/system resource get uptime] >= $deadline) do={ :error "Docker Hub timeout. Check /container print and the container log." }
    :delay 2s
  }
  $hubRestore changed=$hubTemporary owned=$hubDisk prior=$hubPriorTmp
  :set hubDisk
  :set hubTemporary false
  :if ([/container get $instance image-id] != $digest) do={ :error "Unexpected OCI image ID. Do not start." }
  :if ($upx && $base = $internal && [/system resource get free-hdd-space] < 16777216) do={ :error "Less than 16 MiB free after extraction. Use an external disk." }
  :if ($diskChoice != "internal" && [:pick [/disk find where mount-point=$diskChoice and mounted=yes] 0] != ($diskIds->$diskChoice)) do={ :error "Installation disk changed" }
  :foreach fileName in=$steps do={
    :local destination ($base . "/" . $fileName)
    /file add name=$destination type=file
    :local stepId [/file find where name=$destination]
    /file set $stepId contents=($stepData->$fileName)
    :if ([:convert [/file get $stepId contents] from=raw to=hex transform=sha512] != ($stepHashes->$fileName)) do={ :error ("Cannot verify saved script: " . $fileName) }
  }
  :set stepData
} do={
  :do { $hubRestore changed=$hubTemporary owned=$hubDisk prior=$hubPriorTmp } on-error={ :put "Check uvpn096hub, tmpdir and registry-url before retrying." }
  :do { $hubDiscard cid=$instance vid=$hubVeth path=$root } on-error={ :put "Container left inactive. Check the installation folder." }
  :if ([:typeof $hubDir] = "id" && [:len [/container find where name="universal-vpn-core"]] = 0) do={
    :do {
      :local emptyFolder true
      :foreach entry in=[/file find] do={
        :if ([:pick [/file get $entry name] 0 ([:len $base] + 1)] = ($base . "/")) do={ :set emptyFolder false }
      }
      :if ($emptyFolder && [/file get $hubDir name] = $base && [/file get $hubDir type] = "directory") do={ /file remove $hubDir }
    } on-error={}
  }
  :error ("Docker Hub: " . $pullProblem)
}
:put "Image ID verified. Configuring the LAN panel."
/file add name=$marker type=file
/file set [find where name=$marker] contents="uvpnc-0.96b"
:if ([/file get [find where name=$marker] contents] != "uvpnc-0.96b") do={ :error "Cannot write 0.96b installation marker" }
:local vWorkerStage false
:local restOwned false
:onerror installError in={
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
  $checkVethSlot
  :set vWorkerStage true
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
  /container set $instance mountlists=uvpn-main envlists=uvpn-main
} do={
  :do { $hubDiscard cid=$instance path=$root } on-error={ :put "Check the stopped container and 04-uninstall.rsc." }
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
:if ([:len [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]] != 1 || [/container get $instance stopped] != true || [/container get $instance image-id] != $digest || [/container get $instance privileged] = true) do={ :error "Container changed before startup" }
:if ([:tostr [/container get $instance mountlists]] != "uvpn-main" || [:tostr [/container get $instance envlists]] != "uvpn-main") do={ :error "Wrong container bindings" }
:local enableFile ($base . "/02-enable-routing.rsc")
:if ([:convert [/file get [find where name=$enableFile] contents] from=raw to=hex transform=sha512] != ($stepHashes->"02-enable-routing.rsc")) do={ :error "Routing script changed" }
/container set $instance start-on-boot=yes
/container start $instance
/import file-name=$enableFile
:put ("Universal VPN Core " . $hubRelease . " from Docker Hub installed in " . $base)
:foreach localIp in=[:toarray $panelAddresses] do={ :put ("Panel from LAN: http://" . $localIp . ":19091/") }
}
