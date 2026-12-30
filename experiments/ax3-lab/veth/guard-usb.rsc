{
# Preview by default. Change the mount template only after explicit confirmation
# for one previously bound volume while Universal VPN Core is stopped.
:global uvpnGuardRestore
:local ugConfirm [:tostr $uvpnGuardRestore]
:set uvpnGuardRestore ""
:local ugRows [/ip firewall address-list find where list="uvpn-guard-drive" and disabled=yes and comment~"^uvpn-guard/v1 disk,"]
:if ([:len $ugRows]=0) do={:error "No saved UvpnC volume identity"}
:local ugC [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
:if ([:len $ugC]!=1) do={:error "Check UvpnC owner"}
:local ugMounts [:tostr [/container get $ugC mountlists]]
:local ugData [/container mounts find where list=$ugMounts and dst="/etc/mihomo"]
:if ([:len $ugData]!=1) do={:error "Expected a unique data mount"}
:local ugSeen [:toarray ""]
:local ugApplied false
:foreach ugRow in=$ugRows do={
    :local ugMeta [:toarray [/ip firewall address-list get $ugRow comment]]
    :local ugUUID [:tostr ($ugMeta->1)]
    :local ugOld [:tostr ($ugMeta->2)]
    :if ([:len $ugMeta]!=3 || [:len $ugUUID]<8 || !($ugUUID~"^[a-zA-Z0-9-]+\$") || !($ugOld~"^[a-zA-Z0-9_-]+\$")) do={:error "Invalid saved volume reference"}
    :local ugDisks [/disk find where fs-uuid=$ugUUID and mounted=yes]
    :if ([:len $ugDisks]!=1) do={:error ("Volume for " . $ugOld . " is missing or ambiguous")}
    :local ugNow [:tostr [/disk get $ugDisks mount-point]]
    :if (!($ugNow~"^[a-zA-Z0-9_-]+\$")) do={:error "Check the current mount name"}
    :local ugField [:tostr [/ip firewall address-list get $ugRow address]]
    :local ugPath ""
    :if ($ugField="127.0.0.11") do={:set ugPath [:tostr [/container get $ugC root-dir]]}
    :if ($ugField="127.0.0.12") do={:set ugPath [:tostr [/container mounts get $ugData src]]}
    :if ($ugField="127.0.0.13") do={:set ugPath [:tostr [/container get $ugC layer-dir]]}
    :if ([:pick $ugPath 0 1]="/") do={:set ugPath [:pick $ugPath 1 [:len $ugPath]]}
    :if ([:pick $ugPath 0 ([:len $ugOld]+1)]!=($ugOld . "/")) do={:error "Container paths have changed. Check them manually"}
    :local ugExpected ($ugNow . [:pick $ugPath [:len $ugOld] [:len $ugPath]])
    :local ugFound [/file find where name=$ugExpected]
    :if ([:len $ugFound]!=1) do={:error "Expected path is missing on this volume"}
    :local ugType [/file get $ugFound type]
    :if ($ugType!="directory" && !($ugField="127.0.0.11" && $ugType="container store")) do={:error "Unexpected volume contents"}
    :if ($ugField="127.0.0.12" && [:len [/file find where name=($ugExpected . "/native/active.json") and size>0]]!=1) do={:error "Saved configuration not found. Refusing to bind an empty directory"}
    :if (!($ugUUID in $ugSeen)) do={
        :set ugSeen ($ugSeen,$ugUUID)
        :if ($ugOld=$ugNow) do={:put ("OK: " . $ugOld . " is mounted on the expected filesystem")} else={
            :if ([:len [/disk find where mounted=yes and mount-point=$ugOld]]!=0 || [:len [/file find where name=$ugOld]]!=0) do={:error ("Mount point " . $ugOld . " is occupied. No changes made")}
            :local ugKey ($ugNow . ":" . $ugOld . ":" . $ugUUID)
            :put ("Same filesystem: " . $ugNow . " -> " . $ugOld)
            :if ($ugConfirm="") do={:put (":global uvpnGuardRestore \"" . $ugKey . "\"; /import file-name=uvpn-guard-usb.rsc")}
        }
    }
}
# Recheck identity and path immediately before a single configuration write.
:if ([:len $ugConfirm]>0) do={
    :if (![/container get $ugC stopped]) do={:error "Stop UvpnC before restoring its disk path"}
    :foreach ugRow in=$ugRows do={
        :local ugMeta [:toarray [/ip firewall address-list get $ugRow comment]]
        :local ugUUID [:tostr ($ugMeta->1)]
        :local ugOld [:tostr ($ugMeta->2)]
        :local ugD [/disk find where fs-uuid=$ugUUID and mounted=yes]
        :if ([:len $ugD]!=1) do={:error "Volume changed during check"}
        :local ugNow [:tostr [/disk get $ugD mount-point]]
        :if (!$ugApplied && $ugNow!=$ugOld && $ugConfirm=($ugNow . ":" . $ugOld . ":" . $ugUUID)) do={
            :if ([:len [/disk find where mounted=yes and mount-point=$ugOld]]!=0 || [:len [/file find where name=$ugOld]]!=0 || [/disk get $ugD mount-read-only]) do={:error "Mount point occupied or read-only"}
            :foreach ugOther in=[/container find] do={
                :if ([:typeof [:find [:tostr [/container get $ugOther root-dir]] ($ugNow . "/")]]="num" || [:typeof [:find [:tostr [/container get $ugOther layer-dir]] ($ugNow . "/")]]="num") do={:error "Another container uses the disk"}
            }
            :foreach ugOther in=[/container mounts find] do={
                :if ([:typeof [:find [:tostr [/container mounts get $ugOther src]] ($ugNow . "/")]]="num") do={:error "Another mount uses the new path"}
            }
            /disk set $ugD mount-point-template=$ugOld
            :set ugApplied true
            :delay 4s
            :if ([:len [/disk find where mounted=yes and fs-uuid=$ugUUID and mount-point=$ugOld]]!=1) do={:error "Mount point not confirmed. Inspect /disk print detail"}
            :put ("Verified " . $ugOld . ". Review the volume before starting UvpnC.")
        }
    }
    :if (!$ugApplied) do={:error "Confirmation expired or did not match the preview"}
}
}
