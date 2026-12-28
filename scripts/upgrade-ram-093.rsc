{
:global uvpnRamConfirm
:local uxAllowed ($uvpnRamConfirm="UPDATE-0.93b")
:set uvpnRamConfirm
:local uxJob [:rndstr length=32 from="0123456789abcdef"]
:local uxOriginalSet [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $uxOriginalSet]!=1) do={:error "Expected a running UvpnC installation"}
:local uxOld [/container get $uxOriginalSet image-id]
:local uxArch [/system resource get architecture-name]
:local uxNew ""
:local uxFrom ""
:local uxImage ""
:local uxNeed 0
:local uxPayload 0
:local uxTargetBlocks 0
:local uxGrowth 0
:local uxPinned false
:if ($uxOld="0769ddfcb60f33badb76c4050a1de59958156b1470ccce67dd884c63bfe14e14" && $uxArch="arm64") do={
    :set uxNew "bc89f4c63c25a03f3f637422f6526fa71719f28570c6d1809a671cf2118556cf"
    :set uxImage "golddragon86/universal-vpn-core:0.93b-arm64"
    :set uxPayload 72802432
    :set uxTargetBlocks 75558912
    :set uxGrowth 0
    :set uxNeed 167772160
    :set uxFrom "0.9b"
}
:if ($uxOld="de205bb0e939726242fac5d6adf428feb8e77528b0d9204904694fbb20beef35" && $uxArch="arm64") do={
    :set uxNew "aed9a582c7c23c932c5ae1b7f917d81a6b580b34812e1c9d5b157fb8ced9b649"
    :set uxImage "golddragon86/universal-vpn-core:0.93b-arm64-upx"
    :set uxPayload 28615784
    :set uxTargetBlocks 31371264
    :set uxGrowth 0
    :set uxNeed 150994944
    :set uxFrom "0.9b"
}
:if ($uxOld="19425c74246e333bd5ca78d54066827195fcbc3f9d8ec4a64f4f68829bbf482c" && $uxArch="arm") do={
    :set uxNew "5f43c2fbc4b3f7e34cd243ffda0ab93a8ce290e31c8fbf0fb1b529497ba92b27"
    :set uxImage "golddragon86/universal-vpn-core:0.93b-armv7"
    :set uxPayload 67925687
    :set uxTargetBlocks 70787072
    :set uxGrowth 0
    :set uxNeed 167772160
    :set uxFrom "0.9b"
}
:if ($uxOld="66637ec2f055bec8320633bfba5fe67a14ee62a2b0452dc105b2b6a53c8caaf4" && $uxArch="arm") do={
    :set uxNew "fedb88bf0705db48449dac64f9c87cebc9c8899d265def2b275e39d8a2c1e5a1"
    :set uxImage "golddragon86/universal-vpn-core:0.93b-armv7-upx"
    :set uxPayload 23241939
    :set uxTargetBlocks 26103808
    :set uxGrowth 0
    :set uxNeed 134217728
    :set uxFrom "0.9b"
}
:if ($uxOld="a218b6929e3de2ff0c7127233a189b2c138a00eeeed69d9b978b3309582a9b7c" && $uxArch="arm64") do={
    :set uxNew "bc89f4c63c25a03f3f637422f6526fa71719f28570c6d1809a671cf2118556cf"
    :set uxImage "golddragon86/universal-vpn-core:0.93b-arm64"
    :set uxPayload 72802432
    :set uxTargetBlocks 75558912
    :set uxGrowth 0
    :set uxNeed 167772160
    :set uxFrom "0.91b"
}
:if ($uxOld="5e5c242850f85705143ea78b6590a0135c571c22ba963ae183fdfdbed968861f" && $uxArch="arm64") do={
    :set uxNew "aed9a582c7c23c932c5ae1b7f917d81a6b580b34812e1c9d5b157fb8ced9b649"
    :set uxImage "golddragon86/universal-vpn-core:0.93b-arm64-upx"
    :set uxPayload 28615784
    :set uxTargetBlocks 31371264
    :set uxGrowth 0
    :set uxNeed 150994944
    :set uxFrom "0.91b"
}
:if ($uxOld="e34343fbf1ad9010475b9239fe2690729504de56de5f4922c8f35044d2128b28" && $uxArch="arm") do={
    :set uxNew "5f43c2fbc4b3f7e34cd243ffda0ab93a8ce290e31c8fbf0fb1b529497ba92b27"
    :set uxImage "golddragon86/universal-vpn-core:0.93b-armv7"
    :set uxPayload 67925687
    :set uxTargetBlocks 70787072
    :set uxGrowth 0
    :set uxNeed 167772160
    :set uxFrom "0.91b"
}
:if ($uxOld="c9c418f47ff93245bb8bfd49b57dfa97e2c8ac46f0b91e154d39ac7180f27518" && $uxArch="arm") do={
    :set uxNew "fedb88bf0705db48449dac64f9c87cebc9c8899d265def2b275e39d8a2c1e5a1"
    :set uxImage "golddragon86/universal-vpn-core:0.93b-armv7-upx"
    :set uxPayload 23241939
    :set uxTargetBlocks 26103808
    :set uxGrowth 0
    :set uxNeed 134217728
    :set uxFrom "0.91b"
}
:if ($uxOld="e22035031223fefb37f90b60dbe33323d39ff9cde011757fac597d5edbf60546" && $uxArch="arm64") do={
    :set uxNew "bc89f4c63c25a03f3f637422f6526fa71719f28570c6d1809a671cf2118556cf"
    :set uxImage "golddragon86/universal-vpn-core:0.93b-arm64"
    :set uxPayload 72802432
    :set uxTargetBlocks 75558912
    :set uxGrowth 94208
    :set uxNeed 167772160
    :set uxFrom "0.92b"
}
:if ($uxOld="e298f4c239d74b822181ecf7f1fffdf30917412663c7bed7487f7f11934454e4" && $uxArch="arm64") do={
    :set uxNew "aed9a582c7c23c932c5ae1b7f917d81a6b580b34812e1c9d5b157fb8ced9b649"
    :set uxImage "golddragon86/universal-vpn-core:0.93b-arm64-upx"
    :set uxPayload 28615784
    :set uxTargetBlocks 31371264
    :set uxGrowth 40960
    :set uxNeed 150994944
    :set uxFrom "0.92b"
}
:if ($uxOld="f0e11e68a0c28ec3e2b49b04cdeb24b9c721e6cb430773be099f71626699575b" && $uxArch="arm") do={
    :set uxNew "5f43c2fbc4b3f7e34cd243ffda0ab93a8ce290e31c8fbf0fb1b529497ba92b27"
    :set uxImage "golddragon86/universal-vpn-core:0.93b-armv7"
    :set uxPayload 67925687
    :set uxTargetBlocks 70787072
    :set uxGrowth 73728
    :set uxNeed 167772160
    :set uxFrom "0.92b"
}
:if ($uxOld="87bb7a5a9624f30444f4b2f506f96903994df6dc2cb3080c3fabb00c50badb3b" && $uxArch="arm") do={
    :set uxNew "fedb88bf0705db48449dac64f9c87cebc9c8899d265def2b275e39d8a2c1e5a1"
    :set uxImage "golddragon86/universal-vpn-core:0.93b-armv7-upx"
    :set uxPayload 23241939
    :set uxTargetBlocks 26103808
    :set uxGrowth 28672
    :set uxNeed 134217728
    :set uxFrom "0.92b"
}
:if ([:len $uxNew]!=64) do={:error "Expected an official 0.9b, 0.91b or 0.92b ARM image"}
:if (![/system device-mode get fetch]) do={:error "Terminal bridge needs fetch for a local health check"}
:local uxAddr [:tostr [/interface veth get [find where name="uvpn-main-veth"] address]]
:local uxIp [:toip [:pick $uxAddr 0 [:find $uxAddr "/"]]]
:if ([:typeof $uxIp]!="ip") do={:error "Invalid VETH address"}
:local uxUrl ("http://" . $uxIp . ":9091/api/native/upgrade-check")
:local uxStatus [:deserialize ([/tool fetch url=$uxUrl output=user as-value idle-timeout=5s]->"data") from=json options=json.no-string-conversion]
:if (($uxStatus->"ready")!=true || ($uxStatus->"trial")!=false || [:len ($uxStatus->"version")]=0) do={:error "Original panel is not ready"}
:set uxFrom ($uxStatus->"version")
:local uxRoot ""
:local uxFile "uvpn-upgrade/previous.tar"
:local uxTrial "uvpn-check-ram"
:local uxService "universal-vpn-core"
:local uxIface "uvpn-main-veth"
:local uxGroup "uvpn-main"
:local uxRam
:local uxReceipt
:local uxPrevious ""
:local uxOriginal
:local uxBackup ""
:local uxCurrent
:local uxProbe
:local uxDown false
:local uxDeleted false
:local uxTmpTouched false
:local uxRegistryTouched false
:local uxBeforeTmp [:tostr [/container config get tmpdir]]
:local uxBeforeReg [:tostr [/container config get registry-url]]
:local uxStep "preflight"
:local uxWrite do={
    :if ([/file get $receipt name]!="uvpn-upgrade/state.txt") do={:error "receipt changed"}
    /file set $receipt contents=$value
    :if ([/file get $receipt contents]!=$value) do={:error "receipt write"}
}
:local uxOne do={
    :local hits [/container find where name=$service and interface="uvpn-main-veth"]
    :if ([:len $hits]!=1 || [:len [/container find where name=$service]]!=1) do={:error "ambiguous container"}
    :local item [:pick $hits 0]
    :if ([/container get $item root-dir]!=$path || [/container get $item privileged]) do={:error "root or privileges changed"}
    :return $item
}
:local uxExtract do={
    :local end ([/system resource get uptime]+6m)
    :while ([/system resource get uptime]<$end) do={
        :delay 1s
        :if ([/container get $item "download/extract failed"]=true) do={:return false}
        :if ([/container get $item stopped]=true) do={:return true}
    }
    :return false
}
:local uxStop do={
    :if ([/container get $item running]=true) do={/container stop $item}
    :for tick from=1 to=45 do={
        :if ([/container get $item stopped]=true) do={:return true}
        :delay 1s
    }
    :return false
}
:local uxRemove do={
    :if ([/container get $item name]!=$service || [/container get $item root-dir]!=$path || [:tostr [/container get $item interface]]!="uvpn-main-veth") do={:error "unowned container"}
    :if ([/container get $item stopped]!=true && [/container get $item "download/extract failed"]!=true) do={:error "container still busy"}
    /container remove $item
    :for tick from=1 to=60 do={
        :delay 1s
        :if ([:len [/container find where name=$service]]=0 && [:len [/file find where name=[:pick $path 1 [:len $path]]]]=0) do={:return true}
    }
    :error "container removal timeout"
}
:local uxBindings do={
    :if ([:tostr [/container get $item mountlists]]!="uvpn-main" || [:tostr [/container get $item envlists]]!="uvpn-main") do={:error "unexpected bindings"}
    :if ([/container get $item privileged] || [:len [/container get $item env]]>0 || [:len [/container get $item mount]]>0 || [:len [/container get $item devices]]>0) do={:error "unsupported container options"}
    :local data [/container mounts find where list="uvpn-main" and dst="/etc/mihomo" and mode=rw]
    :if ([:len $data]!=1 || [:tostr [/container mounts get $data src]]!=$volume) do={:error "data volume changed"}
}
:local uxFree do={
    :local target $path
    :if ($target~"^/(flash/)?universal-vpn/rootfs") do={:return [/system resource get free-hdd-space]}
    :local diskName [:pick $target 1 [:find $target "/" 1]]
    :local diskId [/disk find where mount-point=$diskName and mounted=yes and mount-filesystem=yes]
    :if ([:len $diskId]!=1 || [/disk get $diskId type]="tmpfs" || [/disk get $diskId mount-read-only]=true) do={:error "persistent disk missing"}
    :return [/disk get $diskId free]
}
:local uxReady do={
    :local hits 0
    :for tick from=1 to=50 do={
        :delay 2s
        :local good false
        :if ([/container get $item running]=true) do={
            :do {
                :local reply [/tool fetch url=$url output=user as-value idle-timeout=3s]
                :local info [:deserialize ($reply->"data") from=json options=json.no-string-conversion]
                :if (($info->"ready")=true && ($info->"trial")=false && ($info->"version")=$version) do={:set good true}
            } on-error={}
        }
        :if ($good) do={:set hits ($hits + 1)} else={:set hits 0}
        :if ($hits=3) do={:return true}
    }
    :return false
}
:local uxRestoreConfig do={
    :if ($reg && [/container config get registry-url]="https://registry-1.docker.io") do={/container config set registry-url=""}
    :local live [:tostr [/container config get tmpdir]]
    :if ($tmp && ($live="/uvpn-upgrade" || $live="uvpn-upgrade")) do={
        /container config set tmpdir=$prior
        :if ([:tostr [/container config get tmpdir]]!=$prior) do={:error "cannot restore tmpdir"}
    }
}
:local uxCleanup do={
    :local ids [/disk find where slot="uvpn-upgrade" and mount-point="uvpn-upgrade" and type="tmpfs"]
    :if ([:len $ids]!=1 || [:pick $ids 0]!=$diskId) do={:error "RAM disk changed"}
    :if ([:tostr [/container config get tmpdir]]~"^/?uvpn-upgrade") do={:error "temporary directory in use"}
    :foreach c in=[/container find] do={
        :if ([/container get $c "downloading/extracting"]=true || [:tostr [/container get $c root-dir]]~"^/?uvpn-upgrade/") do={:error "RAM disk in use"}
    }
    :foreach entry in=[/file find where name~"^uvpn-upgrade/"] do={
        :local fn [/file get $entry name]
        :if ($fn!="uvpn-upgrade/state.txt" && $fn!="uvpn-upgrade/previous.tar") do={:error "unknown RAM file"}
    }
    :do {/disk remove $diskId} on-error={:delay 1s}
    :delay 1s
    :if ([:len [/disk find where slot="uvpn-upgrade"]]>0) do={:error "temporary disk not released"}
}
:if ([:len [/disk find where slot="uvpn-upgrade" or mount-point="uvpn-upgrade"]]>0 || [:len [/file find where name="uvpn-upgrade"]]>0 || [:len [/container find where name=$uxTrial]]>0) do={:error "RAM update already active or recovery pending"}
:if ($uxBeforeTmp~"^/?uvpn-upgrade" || [:len [/container config get layer-dir]]>0) do={:error "custom layer storage"}
:if ([:len $uxBeforeReg]>0 && $uxBeforeReg!="https://registry-1.docker.io" && $uxBeforeReg!="https://registry-1.docker.io/") do={
    :if (!$uxPinned || [:pick $uxBeforeReg 0 8]!="https://") do={:error "different registry"}
}
:if ([:len $uxBeforeReg]=0 && ([:len [/container config get username]]>0 || [:len [/container config get password]]>0)) do={:error "registry credentials without URL"}
:if ([:len [/container find where interface=$uxIface]]!=1 || [:len [/container find where name=$uxService]]!=1) do={:error "not a dedicated VETH"}
:foreach c in=[/container find] do={:if ([/container get $c "downloading/extracting"]=true) do={:error "other image download"}}
:set uxOriginal [:pick [/container find where name=$uxService and interface=$uxIface and running=yes] 0]
:if ([:typeof $uxOriginal]!="id" || [/container get $uxOriginal image-id]!=$uxOld || $uxOld=$uxNew) do={:error "source changed"}
:set uxRoot [:tostr [/container get $uxOriginal root-dir]]
:if (!($uxRoot~"^/([a-zA-Z0-9._-]+/)?universal-vpn/rootfs(-09|-092)?\$") || $uxRoot~"/[.][.]?/") do={:error "unexpected root"}
:local uxData [/container mounts find where list=$uxGroup and dst="/etc/mihomo" and mode=rw]
:if ([:len $uxData]!=1) do={:error "missing data volume"}
:local uxVolume [:tostr [/container mounts get $uxData src]]
:local uxBase [:pick $uxRoot 0 [:find $uxRoot "/rootfs"]]
:if ($uxVolume!=($uxBase . "/data") && $uxVolume!=($uxBase . "/data-09") && $uxVolume!=($uxBase . "/data-092")) do={:error "unexpected data location"}
:foreach m in=[/container mounts find] do={
    :local src [:tostr [/container mounts get $m src]]
    :if ($src=$uxRoot || [:pick $src 0 ([:len $uxRoot]+1)]=($uxRoot . "/") || $src~"^/?uvpn-upgrade") do={:error "shared storage"}
}
$uxBindings item=$uxOriginal volume=$uxVolume
:foreach k in={"cmd";"entrypoint";"user";"workdir";"layer-dir";"cpu-list";"hostname"} do={:if ([:len [:tostr [/container get $uxOriginal $k]]]>0) do={:error "unsupported override"}}
:local uxSize [/container get $uxOriginal container-size]
:local uxDns [:tostr [/container get $uxOriginal dns]]
:local uxBoot [/container get $uxOriginal start-on-boot]
:local uxLog [/container get $uxOriginal logging]
:local uxHigh [/container get $uxOriginal memory-high]
:local uxHard [/container get $uxOriginal memory-max]
:local uxNote [:tostr [/container get $uxOriginal comment]]
:local uxFreeStart [$uxFree path=$uxRoot]
:if ([:typeof $uxSize]!="num" || $uxSize<1048576 || $uxSize>100663296 || $uxFreeStart<(1048576 + $uxGrowth)) do={:error "image growth or insufficient disk"}
:if ([:len $uxDns]=0 || [/system resource get free-memory]<33554432) do={:error "missing DNS or insufficient memory"}
:if (!$uxPinned) do={
:foreach uxHost in={"registry-1.docker.io";"auth.docker.io";"production.cloudfront.docker.com"} do={
    :local resolved [:resolve domain-name=$uxHost type=ipv4]
    :if ($resolved in 198.18.0.0/16 && [:len [/ip route find where dst-address="198.18.0.0/16" and comment="uvpn-main: routing" and disabled=no]]>0) do={
        :local hostRoute ([:tostr $resolved] . "/32")
        :if ([:len [/ip route find where dst-address=$hostRoute and active=yes and routing-table="main"]]=0) do={ :error ("Registry DNS depends on this VPN. Check upstream DNS for " . $uxHost) }
    }
}
}
:local uxKeep false
:local uxPrefix ($uxJob . "/" . $uxOld . "/" . $uxNew . "/")
:local uxResult "failed"
:local uxStable 0
:local uxLen 0
:put ("UvpnC " . $uxFrom . " -> " . $uxImage . " | RAM after stop: " . ($uxNeed / 1048576) . " MiB")
:if (!$uxAllowed) do={:error "Check only. Back up your data, finish pending jobs and drafts, keep power on. Set uvpnRamConfirm to UPDATE-0.93b for this operation."}
:onerror uxWhy in={
    /disk add type=tmpfs slot=uvpn-upgrade tmpfs-max-size=134217728 smb-sharing=no media-sharing=no
    :set uxRam [:pick [/disk find where slot="uvpn-upgrade" and type="tmpfs"] 0]
    :for tick from=1 to=40 do={
        :if ([:len [/file find where name="uvpn-upgrade" and type="disk"]]=1) do={:break}
        :delay 250ms
    }
    :if ([:typeof $uxRam]!="id" || [/disk get $uxRam mount-point]!="uvpn-upgrade" || ![/disk get $uxRam mounted]) do={:error "RAM disk unavailable"}
    :set uxStep "initialize receipt"
    :delay 1s
    :do { /file add name=uvpn-upgrade/state.txt type=file } on-error={:delay 1s}
    :set uxReceipt [:pick [/file find where name="uvpn-upgrade/state.txt"] 0]
    :if ([:typeof $uxReceipt]!="id") do={:error "RAM receipt missing"}
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "-/starting")
    :log info "UvpnC RAM: accepted"
    :delay 4s
    :set uxStep "stop"
    :if ([/container get $uxOriginal image-id]!=$uxOld) do={:error "image changed"}
    :set uxDown true
    :if (![$uxStop item=$uxOriginal]) do={:error "cannot stop"}
    :delay 1s
    :if ([/system resource get free-memory]<$uxNeed) do={:error "not enough RAM after stop"}
    :set uxSize [/container get $uxOriginal container-size]
    :if ([:typeof $uxSize]!="num" || $uxSize<1048576 || $uxSize>100663296) do={:error "invalid source size"}
    # RouterOS can retain a partial container-size from extraction.
    # Reserve for at least the candidate, then measure the imported backup.
    :local uxReserve $uxSize
    :if ($uxTargetBlocks>$uxReserve) do={:set uxReserve $uxTargetBlocks}
    :set uxStep "snapshot"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "-/saving")
    /container save $uxOriginal file=$uxFile
    :for tick from=1 to=200 do={
        :delay 1s
        :local f [/file find where name=$uxFile]
        :if ([:len $f]=1) do={
            :local got [/file get $f size]
            :if ($got=$uxLen && $got>1048576 && ($got % 512)=0) do={:set uxStable ($uxStable+1)} else={:set uxStable 0}
            :set uxLen $got
            :if ($uxStable>=4) do={:break}
        }
    }
    :if ($uxStable<4 || [/disk get $uxRam free]<($uxReserve+8388608) || [/system resource get free-memory]<($uxReserve+33554432)) do={:error "incomplete snapshot or insufficient RAM"}
    # Disk counters in RouterOS lag file sizes. Count the archive itself,
    # rounded to a tmpfs block, instead of subtracting a stale free reading.
    :local uxBeforeProbe ([/disk get $uxRam size] - ((($uxLen + 4095) / 4096) * 4096) - 4096)
    :set uxStep "verify snapshot"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "-/verifying")
    /container add name=$uxTrial file=$uxFile root-dir=uvpn-upgrade/verify interface=$uxIface mountlists=$uxGroup envlists=$uxGroup dns=$uxDns start-on-boot=no logging=no
    :set uxProbe [$uxOne service=$uxTrial path="/uvpn-upgrade/verify"]
    :if (![$uxExtract item=$uxProbe]) do={:error "cannot import backup"}
    :set uxBackup [:tostr [/container get $uxProbe image-id]]
    :local uxCheckSize
    :local uxBlocks 0
    :for tick from=1 to=18 do={
        :delay 1s
        :set uxCheckSize [/container get $uxProbe container-size]
        :set uxBlocks ($uxBeforeProbe - [/disk get $uxRam free])
        :if ($uxBlocks>=$uxTargetBlocks && $uxBlocks>=($uxSize - 4096) && ([:typeof $uxCheckSize]!="num" || $uxCheckSize>1048576)) do={:break}
    }
    # Either reported logical size may lag. Both must fit in the measured allocation.
    :log info ("UvpnC RAM: original " . $uxSize . " unpacked " . $uxBlocks . " compressed " . $uxLen)
    :if ([:len $uxBackup]!=64 || $uxBlocks<($uxSize - 4096) || $uxBlocks>117440512 || [/file get [find where name=$uxFile] size]!=$uxLen) do={:error "snapshot verification failed"}
    :if ([:typeof $uxCheckSize]="num" && $uxCheckSize>1048576 && $uxCheckSize>($uxBlocks + 4096)) do={:error "snapshot size differs"}
    :if ($uxTargetBlocks>$uxBlocks) do={:error "new image requires more space than verified backup"}
    $uxRemove item=$uxProbe service=$uxTrial path="/uvpn-upgrade/verify"
    :set uxProbe
    :for tick from=1 to=10 do={:if ([/disk get $uxRam free]>=67108864) do={:break}; :delay 1s}
    :set uxPrefix ($uxPrefix . $uxBackup . "/")
    :set uxStep "switch"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "switching")
    :if ([$uxOne service=$uxService path=$uxRoot]!=$uxOriginal || [/container get $uxOriginal image-id]!=$uxOld || [:len [/container find where interface=$uxIface]]!=1) do={:error "source changed during backup"}
    $uxBindings item=$uxOriginal volume=$uxVolume
    :if ([/disk get $uxRam free]<67108864 || [:tostr [/container config get tmpdir]]!=$uxBeforeTmp || [:tostr [/container config get registry-url]]!=$uxBeforeReg) do={:error "registry or temporary directory changed"}
    :set uxTmpTouched true
    /container config set tmpdir=uvpn-upgrade
    :if ([:tostr [/container config get tmpdir]]!="/uvpn-upgrade") do={:error "RAM staging unavailable"}
    :if ([:len $uxBeforeReg]=0) do={
        :set uxRegistryTouched true
        /container config set registry-url=https://registry-1.docker.io
    }
    :set uxKeep true
    $uxRemove item=$uxOriginal service=$uxService path=$uxRoot
    :set uxDeleted true
    :set uxStep "download"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "pulling")
    /container add name=$uxService remote-image=$uxImage check-certificate=yes root-dir=$uxRoot interface=$uxIface mountlists=$uxGroup envlists=$uxGroup dns=$uxDns logging=$uxLog memory-high=$uxHigh memory-max=$uxHard start-on-boot=no comment=$uxNote
    :set uxCurrent [$uxOne service=$uxService path=$uxRoot]
    :if (![$uxExtract item=$uxCurrent]) do={:error "download failed"}
    $uxRestoreConfig reg=$uxRegistryTouched tmp=$uxTmpTouched prior=$uxBeforeTmp
    :set uxRegistryTouched false
    :set uxTmpTouched false
    :if ([/container get $uxCurrent image-id]!=$uxNew) do={:error "image digest mismatch"}
    # Check the final allocation after RouterOS has refreshed its counters.
    :local uxRemaining 0
    :for tick from=1 to=10 do={
        :delay 1s
        :set uxRemaining [$uxFree path=$uxRoot]
        :if (($uxRemaining + $uxGrowth + 65536)>=$uxFreeStart) do={:break}
    }
    :if (($uxRemaining + $uxGrowth + 65536)<$uxFreeStart) do={:error "unexpected disk usage"}
    $uxBindings item=$uxCurrent volume=$uxVolume
    :set uxStep "trial"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "trial")
    /container set $uxCurrent start-on-boot=$uxBoot
    /container start $uxCurrent
    :if (![$uxReady item=$uxCurrent url=$uxUrl version="0.93b"]) do={:error "startup not confirmed"}
    :set uxResult "ready"
    :set uxKeep false
    :log info "UvpnC RAM: image confirmed"
} do={
    :log warning ("UvpnC RAM: " . $uxStep . " failed: " . $uxWhy)
    :do { $uxRestoreConfig reg=$uxRegistryTouched tmp=$uxTmpTouched prior=$uxBeforeTmp } on-error={:log error "UvpnC RAM: check registry and tmpdir"}
    :if ([:typeof $uxProbe]="id") do={
        :do { $uxRemove item=$uxProbe service=$uxTrial path="/uvpn-upgrade/verify" } on-error={:log warning "UvpnC RAM: check stopped verification container"}
    }
    :if ($uxDown) do={
        :onerror uxRecovery in={
            :if ($uxDeleted) do={
                :if ([:typeof $uxCurrent]="id") do={
                    :if ([$uxOne service=$uxService path=$uxRoot]!=$uxCurrent) do={:error "candidate changed"}
                    :if ([/container get $uxCurrent running]=true) do={
                        :if (![$uxStop item=$uxCurrent]) do={:error "candidate busy"}
                    }
                    $uxRemove item=$uxCurrent service=$uxService path=$uxRoot
                }
                :if ([:len [/container find where name=$uxService or interface=$uxIface]]>0 || [/file get [find where name=$uxFile] size]!=$uxLen) do={:error "restore blocked"}
                /container add name=$uxService file=$uxFile root-dir=$uxRoot interface=$uxIface mountlists=$uxGroup envlists=$uxGroup dns=$uxDns logging=$uxLog memory-high=$uxHigh memory-max=$uxHard start-on-boot=no comment=$uxNote
                :set uxCurrent [$uxOne service=$uxService path=$uxRoot]
                :if (![$uxExtract item=$uxCurrent] || [/container get $uxCurrent image-id]!=$uxBackup) do={:error "bad restored image"}
                $uxBindings item=$uxCurrent volume=$uxVolume
                /container set $uxCurrent start-on-boot=$uxBoot
            } else={
                :if ([$uxOne service=$uxService path=$uxRoot]!=$uxOriginal || [/container get $uxOriginal image-id]!=$uxOld) do={:error "original changed"}
                :set uxCurrent $uxOriginal
                :set uxPrefix ($uxJob . "/" . $uxOld . "/" . $uxNew . "/" . $uxOld . "/")
            }
            $uxWrite receipt=$uxReceipt value=($uxPrefix . "restoring")
            :if ([/container get $uxCurrent running]!=true) do={/container start $uxCurrent}
            :if (![$uxReady item=$uxCurrent url=$uxUrl version=$uxFrom]) do={:error "old panel not confirmed"}
            :set uxResult "rollback"
            :set uxKeep false
            :log warning "UvpnC RAM: previous system confirmed"
        } do={
            :set uxKeep true
            :log error ("UvpnC RAM: recovery required. Do not reboot. " . $uxRecovery)
        }
    }
}
:if ([:typeof $uxRam]="id" && !$uxKeep) do={
    :do { $uxCleanup diskId=$uxRam } on-error={:log warning "UvpnC RAM: check uvpn-upgrade before retrying"}
}
}
