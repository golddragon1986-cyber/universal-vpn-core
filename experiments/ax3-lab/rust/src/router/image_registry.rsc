    :if ($uxInternal) do={
        :if ([/disk get $uxRam mount-point]!="uvpn-upgrade" || [/disk get $uxRam mounted]!=true || [/system resource get free-memory]<$uxStartMin) do={:error "RAM staging unavailable"}
    } else={
        :if ([:len [/file find where name=$uxScratchFile]]=0) do={/file add name=$uxScratchFile type=directory}
        :if ([:len [/file find where name=$uxScratchFile and type="directory"]]!=1) do={:error "invalid USB tmpdir"}
    }
    :if ([:tostr [/container config get tmpdir]]!=$uxBeforeTmp || [:tostr [/container config get registry-url]]!=$uxBeforeReg) do={:error "registry settings changed"}
    :set uxTmpTouched true
    /container config set tmpdir=$uxScratch
    :if ([:tostr [/container config get tmpdir]]!=$uxScratch) do={:error "USB tmpdir unavailable"}
    :if ([:len $uxBeforeReg]=0) do={
        :set uxRegistryTouched true
        /container config set registry-url=https://registry-1.docker.io
    }
    :set uxPrefix ($uxPrefix . $uxOld . "/")
    :set uxStep "download to USB"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "pulling")
    :log info ("UvpnC USB: pulling with original running, free disk " . [$uxFree path=$uxRoot])
    :for uxTry from=1 to=3 do={
        :if ([$uxUsbDisk path=$uxRoot localRoot=$uxInternal]!=$uxDisk || [$uxFree path=$uxRoot]<$uxNeed || [/container get $uxOriginal running]!=true || [:tostr [/container config get tmpdir]]!=$uxScratch) do={:error "USB changed before retry"}
        :set uxAttempts $uxTry
        /container add name=$uxNext remote-image=$uxImage check-certificate=yes root-dir=$uxNextRoot layer-dir=$uxLayerDir interface=$uxIface mountlists=$uxGroup envlists=$uxGroup dns=$uxDns logging=$uxLog memory-high=$uxHigh memory-max=$uxHard start-on-boot=no comment=$uxNote
        :set uxCurrent [$uxOne service=$uxNext path=$uxNextRoot]
        :if ([$uxExtract item=$uxCurrent]) do={:break}
        :if ($uxTry=3 || [/container get $uxCurrent "download/extract failed"]!=true) do={:error "USB download failed"}
        $uxRemove item=$uxCurrent service=$uxNext path=$uxNextRoot
        :set uxCurrent
        :log warning "UvpnC USB: retrying download"
        :if ($uxTry=1) do={:delay 3s} else={:delay 8s}
    }
    $uxUndoConfig tmp=$uxTmpTouched reg=$uxRegistryTouched folder=$uxScratch prior=$uxBeforeTmp
    :if ([:tostr [/container config get tmpdir]]!=$uxBeforeTmp || [:tostr [/container config get registry-url]]!=$uxBeforeReg) do={:error "check registry settings"}
    :set uxRegistryTouched false
    :set uxTmpTouched false
