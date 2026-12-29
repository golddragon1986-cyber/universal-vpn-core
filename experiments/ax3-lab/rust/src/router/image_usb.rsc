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
:local uxLayerDir ($uxBase . "/layers")
:local uxCacheFile [:pick $uxLayerDir 1 [:len $uxLayerDir]]
:local uxCacheMarker ([:pick $uxBase 1 [:len $uxBase]] . "/image-layers.txt")
:local uxAdopt ([:tostr [/container get $uxOriginal layer-dir]]!=$uxLayerDir)
:if ($uxAdopt) do={
    :local ownerFile [/file find where name=$uxCacheMarker]
    :if ([:len $ownerFile]>0) do={
        :if ([:len $ownerFile]!=1 || [/file get $ownerFile size]>64 || [/file get $ownerFile contents]!="uvpnc-oci-v1") do={:error "foreign cache marker"}
    } else={
        :if ([:len [/file find where name=$uxCacheFile]]>0) do={:error "unmanaged layer directory"}
    }
}
:local uxPreviousLayers [:toarray ""]
# Never adopt a global cache. Only remember actual lower layers of the old
# managed container. get layers also includes the writable root by name.
:if ([:tostr [/container get $uxOriginal layer-dir]]=$uxLayerDir && [:tostr [/container config get layer-dir]]!=$uxLayerDir) do={
    :foreach key in=[/container get $uxOriginal layers] do={
        :if ([:len $key]=64 && $key~"^[a-f0-9]+\$") do={
            :local references [/container layers find where type="layer" and name=$key and layer-dir=$uxLayerDir]
            :if ([:len $references]=1) do={
                :foreach owner in=[/container layers get $references containers] do={
                    :if ($owner=$uxService) do={:set uxPreviousLayers ($uxPreviousLayers,$key)}
                }
            }
        }
    }
}
@CHECK_REUSE@
:if ([:len [/file find where name=[:pick $uxNextRoot 1 [:len $uxNextRoot]]]]>0 || [:len [/container find where root-dir=$uxNextRoot]]>0) do={:error "USB target exists"}
:foreach m in=[/container mounts find] do={
    :local src [:tostr [/container mounts get $m src]]
    :if ($src=$uxNextRoot || [:pick $src 0 ([:len $uxNextRoot]+1)]=($uxNextRoot . "/") || $src=$uxScratch || $src=$uxLayerDir || [:pick $src 0 ([:len $uxLayerDir]+1)]=($uxLayerDir . "/")) do={:error "USB path in use"}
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
    :if ($uxAdopt && [:len [/file find where name=$uxCacheMarker]]=0) do={
        :if ([:len [/file find where name=$uxCacheFile]]>0) do={:error "layer directory appeared"}
        /file add name=$uxCacheMarker type=file contents="uvpnc-oci-v1"
    }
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
        # A cleanup failure must never roll back a healthy image. An
        # unreferenced layer disappears from /container layers on 7.25.3
        # but its container store can remain on disk.
        :foreach key in=$uxPreviousLayers do={
            :local layerFile ($uxCacheFile . "/" . $key)
            :local safe true
            :if ([$uxUsbDisk path=$uxRoot localRoot=$uxInternal]!=$uxDisk || [:tostr [/container config get layer-dir]]=$uxLayerDir || [:tostr [/container get $uxCurrent layer-dir]]!=$uxLayerDir || [/container get $uxCurrent image-id]!=$uxNew || [/container get $uxCurrent running]!=true) do={:error "storage or service changed"}
            :foreach c in=[/container find] do={
                :if ([/container get $c "downloading/extracting"]=true) do={:set safe false}
                :local croot [:tostr [/container get $c root-dir]]
                :if ($croot=$uxLayerDir || [:pick $croot 0 ([:len $uxLayerDir]+1)]=($uxLayerDir . "/")) do={:set safe false}
                :foreach live in=[/container get $c layers] do={:if ($live=$key && [:tostr [/container get $c layer-dir]]=$uxLayerDir) do={:set safe false}}
            }
            :foreach m in=[/container mounts find] do={
                :local src [:tostr [/container mounts get $m src]]
                :if ($src=$uxLayerDir || [:pick $src 0 ([:len $layerFile]+1)]=("/" . $layerFile)) do={:set safe false}
            }
            :local orphan [/file find where name=$layerFile and type="container store"]
            :if ($safe && [:len $orphan]=1 && [:len [/container layers find where name=$key and layer-dir=$uxLayerDir]]=0) do={
                /file remove $orphan
                :log info ("UvpnC: released previous image layer " . $key)
            }
        }
    } on-error={:log warning "UvpnC: check previous container and retained layers"}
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
