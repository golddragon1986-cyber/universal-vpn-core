{
# A single RouterOS job owns the RAM disk, snapshot, trial and recovery.
:local uxJob "@JOB@"
:local uxOld "@OLD@"
:local uxNew "@NEW@"
:local uxImage "@IMAGE@"
@EXTRA@
:local uxPinned @PINNED@
:local uxNeed @NEED@
:local uxLaunch @LAUNCH@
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
:local uxCheckMount
:local uxDown false
:local uxDeleted false
:local uxTmpTouched false
:local uxRegistryTouched false
:local uxBeforeTmp [:tostr [/container config get tmpdir]]
:local uxBeforeReg [:tostr [/container config get registry-url]]
:local uxStep "preflight"
:local uxAttempts 0
:local uxReason "ok"
:local uxFaultFree 0
:local uxRequired $uxNeed
:local uxJournal do={
    :local f [/file find where name=$fileName]
    :if ([:len $f]=0) do={
        /file add name=$fileName type=file contents=$line
    } else={
        :if ([:len $f]!=1 || [/file get $f size]>512 || [:pick [/file get $f contents] 0 6]!="UVPN1|") do={:error "foreign log"}
        /file set $f contents=$line
    }
}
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
    :if ([:pick $target 0 15]="/universal-vpn/" || [:pick $target 0 7]="/flash/") do={:return [/system resource get free-hdd-space]}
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
:if (@USE_REGISTRY@ && [:len $uxBeforeReg]>0 && $uxBeforeReg!="https://registry-1.docker.io" && $uxBeforeReg!="https://registry-1.docker.io/") do={
    :if (!$uxPinned || [:pick $uxBeforeReg 0 8]!="https://") do={:error "different registry"}
}
:if (@USE_REGISTRY@ && [:len $uxBeforeReg]=0 && ([:len [/container config get username]]>0 || [:len [/container config get password]]>0)) do={:error "registry credentials without URL"}
:if ([:len [/container find where interface=$uxIface]]!=1 || [:len [/container find where name=$uxService]]!=1) do={:error "not a dedicated VETH"}
:foreach c in=[/container find] do={:if ([/container get $c "downloading/extracting"]=true) do={:error "other image download"}}
:set uxOriginal [:pick [/container find where name=$uxService and interface=$uxIface and running=yes] 0]
:if ([:typeof $uxOriginal]!="id" || [/container get $uxOriginal image-id]!=$uxOld || $uxOld=$uxNew) do={:error "source changed"}
:set uxRoot [:tostr [/container get $uxOriginal root-dir]]
:if (!($uxRoot~"^/([a-zA-Z0-9._-]+/)?universal-vpn/rootfs(-[0-9][0-9][0-9]?[0-9]?[0-9]?[0-9]?|-usb-a|-usb-b)?\$") || $uxRoot~"/[.][.]?/") do={:error "unexpected root"}
:local uxData [/container mounts find where list=$uxGroup and dst="/etc/mihomo" and mode=rw]
:if ([:len $uxData]!=1) do={:error "missing data volume"}
:local uxVolume [:tostr [/container mounts get $uxData src]]
:local uxBase [:pick $uxRoot 0 [:find $uxRoot "/rootfs"]]
:local uxLogFile ([:pick $uxBase 1 [:len $uxBase]] . "/image-update.txt")
:local uxProofFile ([:pick $uxBase 1 [:len $uxBase]] . "/image-proof.txt")
:local uxDataLeaf [:pick $uxVolume ([:len $uxBase]+1) [:len $uxVolume]]
:if ($uxVolume!=($uxBase . "/" . $uxDataLeaf) || !($uxDataLeaf~"^data(-[0-9][0-9][0-9]?[0-9]?[0-9]?[0-9]?)?\$")) do={:error "unexpected data location"}
:foreach m in=[/container mounts find] do={
    :local src [:tostr [/container mounts get $m src]]
    :if ($src=$uxRoot || [:pick $src 0 ([:len $uxRoot]+1)]=($uxRoot . "/") || $src~"^/?uvpn-upgrade") do={:error "shared storage"}
}
$uxBindings item=$uxOriginal volume=$uxVolume
:local uxSideBySide false
:local uxStartMin 33554432
@OPTIONS@
:local uxSize 0
:if (!$uxSideBySide) do={
    :set uxSize [/container get $uxOriginal container-size]
    :if ([:typeof $uxSize]!="num" || $uxSize<1048576 || $uxSize>100663296) do={:error "unknown source size"}
}
:local uxDns [:tostr [/container get $uxOriginal dns]]
:local uxBoot [/container get $uxOriginal start-on-boot]
:local uxLog [/container get $uxOriginal logging]
:local uxHigh [/container get $uxOriginal memory-high]
:local uxHard [/container get $uxOriginal memory-max]
:local uxNote [:tostr [/container get $uxOriginal comment]]
:local uxFreeStart [$uxFree path=$uxRoot]
:if ($uxPayload<1048576 || $uxPayload>$uxTargetBlocks || $uxTargetBlocks>109051904 || $uxFreeStart<1048576) do={:error "invalid image size or insufficient disk"}
:if ([:len $uxDns]=0) do={:error "missing DNS"}
:if ([/system resource get free-memory]<$uxStartMin) do={:error "insufficient memory"}
:local uxKeep false
:local uxPrefix ($uxJob . "/" . $uxOld . "/" . $uxNew . "/")
:local uxResult "failed"
:local uxStable 0
:local uxLen 0
@LEGACY_PREFLIGHT@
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
    # Leave an identifiable unfinished job if the process dies before the
    # terminal write. This is diagnostic only and never authorizes recovery.
    :do {
        :local uxStartLine ("UVPN1|" . $uxJob . "|failed|unfinished|starting|0|0|" . $uxNeed . "|" . [:tostr [/system clock get date]] . " " . [:tostr [/system clock get time]])
        $uxJournal fileName=$uxLogFile line=$uxStartLine
    } on-error={:log warning "UvpnC: initial image log unavailable"}
    :log info "UvpnC: image update accepted"
    :delay 4s
@TRANSITION@
# Persist only bounded fields, never RouterOS error text, URLs or credentials.
# Early errors have no backup ID. Always emit the same five-field receipt.
:if ([:len $uxPrefix]=163) do={:set uxPrefix ($uxPrefix . "-/")}
:do {
    :if ($uxKeep && $uxDown) do={:set uxReason "recovery"}
    :local uxLine ("UVPN1|" . $uxJob . "|" . $uxResult . "|" . $uxReason . "|" . $uxStep . "|" . $uxAttempts . "|" . $uxFaultFree . "|" . $uxRequired . "|" . [:tostr [/system clock get date]] . " " . [:tostr [/system clock get time]])
    :if ([$uxFree path=$uxRoot]>=65536) do={
        $uxJournal fileName=$uxLogFile line=$uxLine
        $uxJournal fileName=$uxProofFile line=("UVPN1|" . $uxPrefix . $uxResult)
    }
} on-error={:log warning "UvpnC: cannot save image-update.txt"}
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
