{
# A single RouterOS job owns the RAM disk, snapshot, trial and recovery.
:local uxJob "@JOB@"
:local uxOld "@OLD@"
:local uxNew "@NEW@"
:local uxImage "@IMAGE@"
@EXTRA@
:local uxPinned @PINNED@
:local uxNeed @NEED@
:local uxPayload @PAYLOAD@
:local uxTargetBlocks @BLOCKS@
:local uxRoot ""
:local uxFile "uvpn-upgrade/@BACKUP_NAME@"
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
    @METRICS@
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
    :if ($target="/universal-vpn/rootfs" || $target="/flash/universal-vpn/rootfs") do={:return [/system resource get free-hdd-space]}
    :local diskName [:pick $target 1 [:find $target "/" 1]]
    :local diskId [/disk find where mount-point=$diskName and mounted=yes and mount-filesystem=yes]
    :if ([:len $diskId]!=1 || [/disk get $diskId type]="tmpfs" || [/disk get $diskId mount-read-only]=true) do={:error "persistent disk missing"}
    :return [/disk get $diskId free]
}
:local uxReady do={
    :for tick from=1 to=100 do={
        :delay 1s
        :if ([/container get $item running]=true && [/file get $receipt contents]=($expected . "/ok")) do={:return true}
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
@CLEAN_FILES@
    :do {/disk remove $diskId} on-error={:delay 1s}
    :delay 1s
    :if ([:len [/disk find where slot="uvpn-upgrade"]]>0) do={:error "temporary disk not released"}
}
:if ([:len [/disk find where slot="uvpn-upgrade" or mount-point="uvpn-upgrade"]]>0 || [:len [/file find where name="uvpn-upgrade"]]>0 || [:len [/container find where name=$uxTrial]]>0) do={:error "RAM update already active or recovery pending"}
@LAYERS@
:if ([:len $uxBeforeReg]>0 && $uxBeforeReg!="https://registry-1.docker.io" && $uxBeforeReg!="https://registry-1.docker.io/") do={
    :if (!$uxPinned || [:pick $uxBeforeReg 0 8]!="https://") do={:error "different registry"}
}
:if ([:len $uxBeforeReg]=0 && [:len [/container config get username]]>0) do={:error "registry user without URL"}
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
@OPTIONS@
:local uxSize [/container get $uxOriginal container-size]
:local uxDns [:tostr [/container get $uxOriginal dns]]
:local uxBoot [/container get $uxOriginal start-on-boot]
:local uxLog [/container get $uxOriginal logging]
:local uxHigh [/container get $uxOriginal memory-high]
:local uxHard [/container get $uxOriginal memory-max]
:local uxNote [:tostr [/container get $uxOriginal comment]]
:local uxFreeStart [$uxFree path=$uxRoot]
:if ([:typeof $uxSize]!="num" || $uxSize<1048576 || $uxSize>100663296 || $uxPayload>$uxTargetBlocks || $uxFreeStart<1048576) do={:error "invalid image size or insufficient disk"}
:if ([:len $uxDns]=0 || [/system resource get free-memory]<33554432) do={:error "missing DNS or insufficient memory"}
:local uxKeep false
:local uxPrefix ($uxJob . "/" . $uxOld . "/" . $uxNew . "/")
:local uxResult "failed"
:local uxStable 0
:local uxLen 0
:onerror uxWhy in={
    :set uxStep "mount RAM disk"
    /disk add type=tmpfs slot=uvpn-upgrade tmpfs-max-size=@TMP_SIZE@ smb-sharing=no media-sharing=no
    :set uxRam [:pick [/disk find where slot="uvpn-upgrade" and type="tmpfs"] 0]
    :local uxMounted false
    :local uxUntil ([/system resource get uptime]+12s)
    :while (!$uxMounted && [/system resource get uptime]<$uxUntil) do={
        :delay 500ms
        :do {
            :set uxMounted (([/disk get $uxRam mounted]=true) && ([:len [/file find where name="uvpn-upgrade" and type="disk"]]=1))
        } on-error={:set uxMounted false}
    }
    :if (!$uxMounted || [:typeof $uxRam]!="id" || [/disk get $uxRam mount-point]!="uvpn-upgrade") do={:error "RAM disk unavailable"}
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
    :for tick from=1 to=15 do={
        :delay 1s
        :if ([/system resource get free-memory]>=$uxNeed) do={:break}
    }
    :if ([/system resource get free-memory]<$uxNeed) do={:error "not enough RAM after stop"}
    :set uxSize [/container get $uxOriginal container-size]
    :if ([:typeof $uxSize]!="num" || $uxSize<1048576 || $uxSize>100663296) do={:error "unknown source size"}
    @BEFORE_SAVE@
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
@SNAPSHOT_CHECK@
    :set uxPrefix ($uxPrefix . $uxBackup . "/")
    :set uxStep "switch"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "switching")
    :if ([$uxOne service=$uxService path=$uxRoot]!=$uxOriginal || [/container get $uxOriginal image-id]!=$uxOld || [:len [/container find where interface=$uxIface]]!=1) do={:error "source changed during backup"}
    $uxBindings item=$uxOriginal volume=$uxVolume
@SWAP@
    $uxBindings item=$uxCurrent volume=$uxVolume
    :set uxStep "trial"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "trial")
    /container start $uxCurrent
    :if (![$uxReady item=$uxCurrent receipt=$uxReceipt expected=($uxPrefix . "trial")]) do={:error "startup not confirmed"}
    /container set $uxCurrent start-on-boot=$uxBoot
    :set uxResult "ready"
    :set uxKeep false
    :log info "UvpnC RAM: image confirmed"
} do={
    :log warning ("UvpnC RAM: " . $uxStep . " failed: " . $uxWhy)
    :do { $uxRestoreConfig reg=$uxRegistryTouched tmp=$uxTmpTouched prior=$uxBeforeTmp } on-error={:log error "UvpnC RAM: check registry and tmpdir"}
    @PROBE_STOP@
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
@RESTORE@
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
            :if (![$uxReady item=$uxCurrent receipt=$uxReceipt expected=($uxPrefix . "restoring")]) do={:error "old panel not confirmed"}
            :set uxResult "rollback"
            :set uxKeep false
            :log warning "UvpnC RAM: previous system confirmed"
        } do={
            :set uxKeep true
            :log error ("UvpnC RAM: recovery required. Do not reboot. " . $uxRecovery)
        }
    }
}
:if ([:typeof $uxReceipt]="id") do={
    :do {
        $uxWrite receipt=$uxReceipt value=($uxPrefix . $uxResult)
        :for tick from=1 to=12 do={
            :delay 1s
            :if ([/file get $uxReceipt contents]=($uxPrefix . $uxResult . "/seen")) do={:break}
        }
    } on-error={:log warning "UvpnC RAM: cannot record final status"}
}
@CLEAN_MOUNTS@
:if ([:typeof $uxRam]="id" && !$uxKeep) do={
    :do { $uxCleanup diskId=$uxRam } on-error={:log warning "UvpnC RAM: check uvpn-upgrade before retrying"}
}
}
