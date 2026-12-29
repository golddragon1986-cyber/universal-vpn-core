    # A release asset needs no registry. Keep the TAR on our own bounded
    # tmpfs and the original container running until RouterOS verifies the ID.
    :set uxStep "download to USB"
    :if ([/disk get $uxRam mount-point]!="uvpn-upgrade" || [/disk get $uxRam mounted]!=true || [/system resource get free-memory]<$uxStartMin) do={:error "RAM staging unavailable"}
    :set uxPrefix ($uxPrefix . $uxOld . "/")
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "pulling")
    :local uxApi "https://api.github.com/repos/golddragon1986-cyber/universal-vpn-core/releases"
    :local uxTar "uvpn-upgrade/target.tar"
    :local uxAsset 0
    @RESOLVE_ASSET@
    :if ($uxAsset<1 || [:len [/file find where name=$uxTar]]!=0) do={:error "invalid asset or path"}
    :set uxAttempts 1
    /tool fetch url=($uxApi . "/assets/" . $uxAsset) http-header-field="Accept: application/octet-stream" dst-path=$uxTar check-certificate=yes
    :if ([/file get [find where name=$uxTar] size]!=$uxTarSize || [/container get $uxOriginal running]!=true || [$uxUsbDisk path=$uxRoot localRoot=$uxInternal]!=$uxDisk || [$uxFree path=$uxRoot]<$uxNeed) do={:error "archive size or disk changed"}
    :if ([:len [/file find where name=[:pick $uxNextRoot 1 [:len $uxNextRoot]]]]>0 || [:len [/container find where name=$uxNext or root-dir=$uxNextRoot]]>0) do={:error "target in use"}
    /container add name=$uxNext file=$uxTar root-dir=$uxNextRoot layer-dir=$uxLayerDir interface=$uxIface mountlists=$uxGroup envlists=$uxGroup dns=$uxDns logging=$uxLog memory-high=$uxHigh memory-max=$uxHard start-on-boot=no comment=$uxNote
    :set uxCurrent [$uxOne service=$uxNext path=$uxNextRoot]
    :if (![$uxExtract item=$uxCurrent]) do={:error "image extraction failed"}
