    :set uxStep "stop"
    :if ([/container get $uxOriginal image-id]!=$uxOld) do={:error "image changed"}
    :set uxDown true
    :if (![$uxStop item=$uxOriginal]) do={:error "cannot stop"}
    :for tick from=1 to=15 do={
        :delay 1s
        :if ([/system resource get free-memory]>=$uxNeed) do={:break}
    }
    :set uxFaultFree [/system resource get free-memory]
    :if ($uxFaultFree<$uxNeed) do={:set uxReason "ram"; :error "not enough RAM after stop"}
    :set uxFaultFree 0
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
    :if ([/system resource get free-memory]<$uxLaunch) do={
        :set uxFaultFree [/system resource get free-memory]
        :set uxRequired $uxLaunch
        :set uxReason "ram"
        :error "UPX launch reserve insufficient before switch"
    }
@SWAP@
    $uxBindings item=$uxCurrent volume=$uxVolume
    :set uxStep "trial"
    :if ([/system resource get free-memory]<$uxLaunch) do={
        :set uxFaultFree [/system resource get free-memory]
        :set uxRequired $uxLaunch
        :set uxReason "ram"
        :error "UPX launch reserve insufficient"
    }
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "trial")
    /container start $uxCurrent
    :if (![$uxReady item=$uxCurrent receipt=$uxReceipt expected=($uxPrefix . "trial")]) do={:error "startup not confirmed"}
    /container set $uxCurrent start-on-boot=$uxBoot
    :set uxResult "ready"
    :set uxKeep false
    :log info "UvpnC RAM: image confirmed"
} do={
    :if ($uxReason="ok") do={
        :set uxReason "switch"
        :if ($uxStep="snapshot" || $uxStep="verify snapshot") do={:set uxReason "backup"}
        :if ($uxStep="prepare verifier" || $uxStep="verify backup and Docker manifest") do={:set uxReason "verifier"}
        :if ($uxStep="download" || $uxStep="stream image") do={:set uxReason "download"}
        :if ($uxStep="direct probe") do={:set uxReason "direct"}
        :if ($uxStep="trial") do={:set uxReason "startup"}
        :if ($uxWhy~"space|disk usage|old space") do={:set uxReason "disk"}
        :if ($uxWhy~"digest|untrusted|wrong seed") do={:set uxReason "integrity"}
    }
    :if ($uxFaultFree=0) do={:set uxFaultFree [/system resource get free-memory]}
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
