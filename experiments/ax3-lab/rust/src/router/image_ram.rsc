#%CLEAN_FILES
    :foreach entry in=[/file find where name~"^uvpn-upgrade/"] do={
        :local fn [/file get $entry name]
        :if ($fn!="uvpn-upgrade/state.txt" && $fn!="uvpn-upgrade/previous.tar" && $fn!="uvpn-upgrade/probe" && $fn!="uvpn-upgrade/probe/direct.txt") do={:error "unknown RAM file"}
    }
#%LAYERS
:if ($uxBeforeTmp~"^/?uvpn-upgrade" || [:len [/container config get layer-dir]]>0) do={:error "custom layer storage"}
#%OPTIONS
:foreach k in={"cmd";"entrypoint";"user";"workdir";"layer-dir";"cpu-list";"hostname"} do={:if ([:len [:tostr [/container get $uxOriginal $k]]]>0) do={:error "unsupported override"}}
#%SNAPSHOT_CHECK
    :local uxReserve $uxSize
    :if ($uxTargetBlocks>$uxReserve) do={:set uxReserve $uxTargetBlocks}
    :if ($uxStable<4 || [/disk get $uxRam free]<($uxReserve+8388608) || [/system resource get free-memory]<($uxReserve+33554432)) do={:error "incomplete snapshot or insufficient RAM"}
    # Disk counters in RouterOS lag file sizes. Count the archive itself,
    # rounded to a tmpfs block, instead of subtracting a stale free reading.
    :local uxCapacity [/disk get $uxRam size]
    :if ([:typeof $uxCapacity]!="num" || $uxCapacity<=$uxLen) do={:error "unknown snapshot capacity"}
    :local uxBeforeProbe ($uxCapacity - ((($uxLen + 4095) / 4096) * 4096) - 4096)
    :set uxStep "verify snapshot"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "-/verifying")
    /container add name=$uxTrial file=$uxFile root-dir=uvpn-upgrade/verify interface=$uxIface mountlists=$uxGroup envlists=$uxGroup dns=$uxDns start-on-boot=no logging=no
    :set uxProbe [$uxOne service=$uxTrial path="/uvpn-upgrade/verify"]
    :if (![$uxExtract item=$uxProbe]) do={:error "cannot import backup"}
    :set uxBackup [:tostr [/container get $uxProbe image-id]]
    :local uxBlocks 0
    :local uxMatches 0
    :for tick from=1 to=18 do={
        :delay 1s
        :local uxProbeFree [/disk get $uxRam free]
        :if ([:typeof $uxProbeFree]!="num" || $uxProbeFree<0) do={:error "unknown snapshot usage"}
        :local uxMeasured ($uxBeforeProbe - $uxProbeFree)
        :if ($uxMeasured=$uxBlocks && $uxMeasured>=($uxSize - 4096)) do={:set uxMatches ($uxMatches + 1)} else={:set uxMatches 0}
        :set uxBlocks $uxMeasured
        :if ($uxMatches>=2) do={:break}
    }
    # container-size can be absent or partial. The successfully imported
    # tmpfs copy measures the allocation without duplicating rootfs on disk.
    :log info ("UvpnC RAM: original " . $uxSize . " unpacked " . $uxBlocks . " compressed " . $uxLen)
    :if ([:len $uxBackup]!=64 || !($uxBackup~"^[0-9a-f]+\$") || $uxMatches<2 || $uxBlocks<($uxSize - 4096) || $uxBlocks>117440512 || [/file get [find where name=$uxFile] size]!=$uxLen) do={:error "snapshot verification failed"}
    # Compare against the actual, verified source, including component changes.
    # Shrinkage is never a credit against the space required to restore the old root.
    :local uxGrowth 0
    :if ($uxTargetBlocks>$uxBlocks) do={:set uxGrowth ($uxTargetBlocks - $uxBlocks)}
@DIRECT_CHECK@
    $uxRemove item=$uxProbe service=$uxTrial path="/uvpn-upgrade/verify"
    :set uxProbe
    :for tick from=1 to=10 do={:if ([/disk get $uxRam free]>=67108864) do={:break}; :delay 1s}
#%SWAP
    :if ([/disk get $uxRam free]<67108864 || [:tostr [/container config get tmpdir]]!=$uxBeforeTmp || [:tostr [/container config get registry-url]]!=$uxBeforeReg) do={:error "registry or temporary directory changed"}
    # Probe the persistent volume again after the snapshot and network checks.
    :set uxStep "snapshot growth"
    :set uxRequired (1048576 + $uxGrowth)
    :set uxReason "disk"
    :local uxAvailable [$uxFree path=$uxRoot]
    :if ([:typeof $uxAvailable]!="num" || $uxAvailable<0) do={:error "unknown source disk space"}
    :if ($uxAvailable<$uxRequired) do={
        :set uxFaultFree $uxAvailable
        :error ("insufficient disk space for image growth: need " . $uxRequired . " free " . $uxAvailable)
    }
    :set uxFreeStart $uxAvailable
    :set uxStep "switch"
    :set uxRequired $uxNeed
    :set uxReason "ok"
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
    :for uxTry from=1 to=3 do={
        :if ([:tostr [/container config get tmpdir]]!="/uvpn-upgrade" || [/system resource get free-memory]<33554432) do={:error "retry not safe"}
        :set uxAttempts $uxTry
        /container add name=$uxService remote-image=$uxImage check-certificate=yes root-dir=$uxRoot interface=$uxIface mountlists=$uxGroup envlists=$uxGroup dns=$uxDns logging=$uxLog memory-high=$uxHigh memory-max=$uxHard start-on-boot=no comment=$uxNote
        :set uxCurrent [$uxOne service=$uxService path=$uxRoot]
        :if ([$uxExtract item=$uxCurrent]) do={:break}
        :if ($uxTry=3 || [/container get $uxCurrent "download/extract failed"]!=true) do={:error "download failed"}
        $uxRemove item=$uxCurrent service=$uxService path=$uxRoot
        :set uxCurrent
        :log warning "UvpnC RAM: retrying download"
        :if ($uxTry=1) do={:delay 3s} else={:delay 8s}
    }
    $uxRestoreConfig reg=$uxRegistryTouched tmp=$uxTmpTouched prior=$uxBeforeTmp
    :set uxRegistryTouched false
    :set uxTmpTouched false
    :if ([/container get $uxCurrent image-id]!=$uxNew) do={:error "image digest mismatch"}
    # Allow the measured growth once. Counter rounding must not consume the reserve.
    :set uxStep "snapshot growth"
    :set uxReason "disk"
    :set uxRequired ($uxFreeStart - $uxGrowth - 65536)
    :if ($uxRequired<1048576) do={:set uxRequired 1048576}
    :for tick from=1 to=10 do={
        :delay 1s
        :local uxRemaining [$uxFree path=$uxRoot]
        :if ([:typeof $uxRemaining]!="num" || $uxRemaining<0) do={:error "unknown remaining disk space"}
        :set uxFaultFree $uxRemaining
        :if ($uxFaultFree>=$uxRequired) do={:break}
    }
    :if ($uxFaultFree<$uxRequired) do={:error "unexpected disk usage"}
    :set uxStep "switch"
    :set uxFaultFree 0
    :set uxRequired $uxNeed
    :set uxReason "ok"
#%RESTORE
                /container add name=$uxService file=$uxFile root-dir=$uxRoot interface=$uxIface mountlists=$uxGroup envlists=$uxGroup dns=$uxDns logging=$uxLog memory-high=$uxHigh memory-max=$uxHard start-on-boot=no comment=$uxNote
#%TMP_SIZE
134217728
#%BACKUP_NAME
previous.tar
#%EXTRA
#%BEFORE_SAVE
#%CLEAN_MOUNTS
:if ([:typeof $uxCheckMount]="id") do={
    :do {
        :if ([/container mounts get $uxCheckMount list]="uvpn-check-net" && [/container mounts get $uxCheckMount src]="/uvpn-upgrade/probe") do={/container mounts remove $uxCheckMount}
    } on-error={:log warning "UvpnC: check temporary probe mount"}
}
#%PROBE_STOP
:if ([:typeof $uxProbe]="id") do={:do { $uxStop item=$uxProbe } on-error={:log warning "UvpnC: check probe"}}
#%METRICS
