#%TMP_SIZE
$uxTmpSize
#%BACKUP_NAME
unused
#%EXTRA
#%METRICS
:log info ("UvpnC USB " . [:pick $value 0 8] . " " . [:pick $value ([:find $value "/" 163]+1) [:len $value]] . " free-ram=" . [/system resource get free-memory])
#%CLEAN_MOUNTS
#%CLEAN_FILES
    :foreach f in=[/file find where name~"^uvpn-upgrade/"] do={
        :if ([/file get $f name]!="uvpn-upgrade/state.txt"@CLEAN_ARCHIVE@) do={:error "unexpected receipt disk contents"}
    }
#%LAYERS
:if ([:len [/container find where name="uvpn-usb-next" or name="uvpn-usb-previous"]]>0) do={:error "unfinished USB update"}
:if ($uxBeforeTmp~"^/?uvpn-upgrade") do={:error "temporary directory busy"}
#%OPTIONS
@USB_DISK@
:local uxLocation "@USB_LOCATION@"
:local uxInternal ($uxLocation=("internal|" . $uxRoot))
:local uxTmpSize 1048576
:local uxDisk [$uxUsbDisk path=$uxRoot localRoot=$uxInternal]
:if ($uxInternal) do={
    :if ($uxDisk!="internal") do={:error "internal root changed"}
} else={
    :if ([:typeof $uxDisk]!="id") do={:error "an active writable USB ext4 volume is required"}
}
@DISK_SETUP@
:set uxSideBySide true
:if ([:len $uxLocation]>0 && $uxLocation!=([:tostr $uxDisk] . "|" . $uxRoot)) do={:error "USB installation changed"}
:if ([$uxFree path=$uxRoot]<$uxNeed) do={:error "USB space changed"}
:local uxNext "uvpn-usb-next"
:local uxPrior "uvpn-usb-previous"
:local uxNextRoot ($uxBase . "/rootfs-usb-a")
:if ($uxNextRoot=$uxRoot) do={:set uxNextRoot ($uxBase . "/rootfs-usb-b")}
:local uxScratch ($uxBase . "/usb-pull")
:if ($uxInternal) do={:set uxScratch "/uvpn-upgrade"}
:local uxScratchFile [:pick $uxScratch 1 [:len $uxScratch]]
:local uxLayerDir [:tostr [/container get $uxOriginal layer-dir]]
:if ([:len $uxLayerDir]=0) do={:set uxLayerDir [:tostr [/container config get layer-dir]]}
:local uxDiskPrefix [:pick $uxRoot 0 ([:find $uxRoot "/" 1]+1)]
:if ($uxInternal) do={
    :if ([:len $uxLayerDir]>0 && $uxLayerDir!="/container-layers" && $uxLayerDir!="/flash/container-layers") do={:error "custom layer storage"}
} else={
    :if ([:len $uxLayerDir]>0 && [:pick $uxLayerDir 0 [:len $uxDiskPrefix]]!=$uxDiskPrefix) do={:error "layer cache is on another disk"}
}
:if ([:len [/file find where name=[:pick $uxNextRoot 1 [:len $uxNextRoot]]]]>0 || [:len [/container find where root-dir=$uxNextRoot]]>0) do={:error "USB target exists"}
:foreach m in=[/container mounts find] do={
    :local src [:tostr [/container mounts get $m src]]
    :if ($src=$uxNextRoot || [:pick $src 0 ([:len $uxNextRoot]+1)]=($uxNextRoot . "/") || $src=$uxScratch) do={:error "USB path in use"}
}
:foreach k in={"user";"workdir";"cpu-list";"hostname";"healthcheck-cmd"} do={:if ([:len [:tostr [/container get $uxOriginal $k]]]>0) do={:error "unsupported override"}}
:local uxEntry [:tostr [/container get $uxOriginal entrypoint]]
:local uxCommand [:tostr [/container get $uxOriginal cmd]]
:if (([:len $uxEntry]>0 || [:len $uxCommand]>0) && ($uxEntry!="/bin/sh" || ($uxCommand!="/usr/local/bin/native-entrypoint.sh" && $uxCommand!="/usr/local/bin/pc-ingress.sh"))) do={:error "unexpected boot command"}
:local uxUndoConfig do={
    :if ($tmp && [:tostr [/container config get tmpdir]]=$folder) do={/container config set tmpdir=$prior}
    :if ($reg && [/container config get registry-url]="https://registry-1.docker.io") do={/container config set registry-url=""}
}
:local uxOwn do={
    :if ([/container get $item root-dir]!=$path || [/container get $item image-id]!=$digest || [:tostr [/container get $item interface]]!="uvpn-main-veth" || [/container get $item privileged]) do={:error "container changed"}
}
#%TRANSITION
    :set uxStep "prepare USB download"
    :if ([$uxUsbDisk path=$uxRoot localRoot=$uxInternal]!=$uxDisk || [$uxFree path=$uxRoot]<$uxNeed) do={:error "USB changed before download"}
@DISK_LOAD@
    :set uxStep "verify new USB image"
    $uxOwn item=$uxCurrent path=$uxNextRoot digest=$uxNew
    $uxOwn item=$uxOriginal path=$uxRoot digest=$uxOld
    $uxBindings item=$uxOriginal volume=$uxVolume
    $uxBindings item=$uxCurrent volume=$uxVolume
    :if ([$uxUsbDisk path=$uxRoot localRoot=$uxInternal]!=$uxDisk || [$uxFree path=$uxRoot]<1048576) do={:error "USB changed before switch"}
    :if ([$uxOne service=$uxService path=$uxRoot]!=$uxOriginal || [$uxOne service=$uxNext path=$uxNextRoot]!=$uxCurrent || [:len [/container find where interface=$uxIface]]!=2 || [/container get $uxOriginal running]!=true || [/container get $uxCurrent stopped]!=true) do={:error "unexpected USB pair"}
    :set uxStep "switch"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "switching")
    :log info "UvpnC USB: candidate verified, stopping previous container"
    :set uxDown true
    :if (![$uxStop item=$uxOriginal]) do={:error "cannot stop original"}
    :if ($uxLaunch>0) do={
        :for tick from=1 to=15 do={:delay 1s; :if ([/system resource get free-memory]>=$uxLaunch) do={:break}}
        :if ([/system resource get free-memory]<$uxLaunch) do={:set uxRequired $uxLaunch; :error "UPX launch reserve insufficient"}
    }
    /container set $uxOriginal name=$uxPrior
    /container set $uxCurrent name=$uxService
    :if ([$uxOne service=$uxService path=$uxNextRoot]!=$uxCurrent) do={:error "USB switch failed"}
    :set uxStep "trial"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "trial")
    /container start $uxCurrent
    :if (![@TRIAL_READY@]) do={:error "startup not confirmed"}
    $uxOwn item=$uxCurrent path=$uxNextRoot digest=$uxNew
    $uxOwn item=$uxOriginal path=$uxRoot digest=$uxOld
    :if ([$uxUsbDisk path=$uxRoot localRoot=$uxInternal]!=$uxDisk || [/container get $uxCurrent running]!=true || [/container get $uxOriginal stopped]!=true) do={:error "USB pair changed after trial"}
    /container set $uxOriginal start-on-boot=no
    /container set $uxCurrent start-on-boot=$uxBoot
    :set uxResult "ready"
    :log info "UvpnC USB: image confirmed"
    :do {
        $uxRemove item=$uxOriginal service=$uxPrior path=$uxRoot
    } on-error={:log warning "UvpnC USB: check stopped previous container"}
} do={
    :set uxReason "switch"
    :set uxFaultFree [/system resource get free-memory]
    :if ($uxStep="download to USB") do={:set uxReason "download"}
    :if ($uxStep="verify new USB image") do={:set uxReason "integrity"}
    :if ($uxStep="trial") do={:set uxReason "startup"}
    :if ($uxWhy~"USB changed|disk|space|tmpdir") do={:set uxReason "disk"}
    :if ($uxWhy~"UPX launch reserve") do={:set uxReason "ram"}
    :log warning ("UvpnC USB: " . $uxStep . " failed: " . $uxWhy)
    :do { $uxUndoConfig tmp=$uxTmpTouched reg=$uxRegistryTouched folder=$uxScratch prior=$uxBeforeTmp } on-error={:log error "UvpnC USB: check tmpdir and registry"}
    :onerror uxRecovery in={
        $uxOwn item=$uxOriginal path=$uxRoot digest=$uxOld
        :if ([$uxUsbDisk path=$uxRoot localRoot=$uxInternal]!=$uxDisk) do={:error "USB disconnected"}
        :if ([:typeof $uxCurrent]="id") do={
            :if ($uxDown) do={
                $uxOwn item=$uxCurrent path=$uxNextRoot digest=$uxNew
                :if (![$uxStop item=$uxCurrent]) do={:error "cannot stop candidate"}
                /container set $uxCurrent start-on-boot=no
                :if ([/container get $uxCurrent name]=$uxService) do={/container set $uxCurrent name=$uxNext}
            }
        }
        :if ($uxDown) do={
            :if ([/container get $uxOriginal name]=$uxPrior) do={/container set $uxOriginal name=$uxService}
            :if ([$uxOne service=$uxService path=$uxRoot]!=$uxOriginal) do={:error "original changed"}
            /container set $uxOriginal start-on-boot=$uxBoot
            $uxWrite receipt=$uxReceipt value=($uxPrefix . "restoring")
            :if ([/container get $uxOriginal running]!=true) do={/container start $uxOriginal}
            :if (![$uxReady item=$uxOriginal receipt=$uxReceipt expected=($uxPrefix . "restoring")]) do={:error "original not confirmed"}
            :set uxResult "rollback"
            :log warning "UvpnC USB: previous system confirmed"
        }
        :if ([:typeof $uxCurrent]="id") do={
            :do { $uxRemove item=$uxCurrent service=$uxNext path=$uxNextRoot } on-error={:log warning "UvpnC USB: check inactive download"}
        }
    } do={
        :set uxKeep true
        :log error ("UvpnC USB: recovery required. " . $uxRecovery)
    }
}
