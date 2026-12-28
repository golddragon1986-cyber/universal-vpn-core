#%TMP_SIZE
67108864
#%BACKUP_NAME
cache/old.tar
#%EXTRA
:local uxHelper "@HELPER@"
:local uxSeed "@SEED@"
:local uxOldLayer "@OLD_LAYER@"
:local uxRegistryImage "golddragon86/universal-vpn-core:@BUILD@-stream-@PLATFORM@"
:local uxStaged @STAGED@
:local uxMountA
:local uxMountB
:local uxMountC
:local uxLimit @SOURCE_BLOCKS@
:local uxRun do={
    :if ([/container get $item stopped]!=true) do={:error "runner not stopped"}
    /container start $item
    :delay 3s
    :for tick from=1 to=300 do={
        :if ([/container get $item stopped]=true) do={
            :local f [/file find where name=$result]
            :if ([:len $f]!=1) do={:error "runner did not confirm"}
            :return [/file get $f contents]
        }
        :delay 1s
    }
    :error "runner timeout"
}
#%METRICS
:log info ("UvpnC stream " . [:pick $value 0 8] . " " . [:pick $value ([:find $value "/" 163]+1) [:len $value]] . " free-ram=" . [/system resource get free-memory] . " free-flash=" . [/system resource get free-hdd-space])
#%CLEAN_FILES
    :foreach entry in=[/file find where name~"^uvpn-upgrade/"] do={
        :local fn [/file get $entry name]
        :if (!($fn~"^uvpn-upgrade/(state[.]txt|cache|tools|helper-layers|verify_work)(/|\$)")) do={:error "unknown RAM file"}
    }
#%LAYERS
:local uxPlatform [:tostr [/system resource get architecture-name]]
:if ($uxPlatform="arm") do={:set uxPlatform "armv7"}
:if ($uxPlatform="x86" || $uxPlatform="i386" || $uxPlatform="i686") do={:set uxPlatform "386"}
:if ($uxPlatform="x86_64" || $uxPlatform="x86-64") do={:set uxPlatform "amd64"}
:if ($uxBeforeTmp~"^/?uvpn-upgrade" || $uxTargetBlocks+65536>$uxLimit || $uxPlatform!="@ARCH@") do={:error "unsupported stream image"}
:if ([:len [/container mounts find where list="uvpn-stream-verify" or list="uvpn-stream-write"]]>0) do={:error "runner mounts already exist"}
:if ($uxStaged) do={
    :if ([:len [/disk find where slot="uvpn-stream-kit" and mount-point="uvpn-stream-kit" and type="tmpfs" and mounted=yes]]!=1 || [:len [/file find where name="uvpn-stream-kit/helper.tar"]]!=1) do={:error "stage the pinned helper on tmpfs"}
}
#%OPTIONS
:foreach k in={"cmd";"entrypoint";"user";"workdir";"cpu-list";"hostname"} do={:if ([:len [:tostr [/container get $uxOriginal $k]]]>0) do={:error "unsupported override"}}
:local uxLayerDir [:tostr [/container get $uxOriginal layer-dir]]
:local uxLayerPath ""
:if ([:len $uxLayerDir]>0) do={
    :if ($uxLayerDir!=($uxBase . "/layers") || $uxLayerDir=[:tostr [/container config get layer-dir]] || [:len [/container find where layer-dir=$uxLayerDir]]!=1) do={:error "shared layer storage"}
    :set uxLayerPath ([:pick $uxLayerDir 1 [:len $uxLayerDir]] . "/" . $uxOldLayer)
    :if ([:len [/file find where name=$uxLayerPath and type="container store"]]!=1) do={:error "unverified old layer"}
} else={
    :if ([:len [/container config get layer-dir]]>0) do={:error "global layer storage"}
}
#%BEFORE_SAVE
/file add name=uvpn-upgrade/cache type=directory
    /file add name=uvpn-upgrade/tools type=directory
#%SNAPSHOT_CHECK
    :if ($uxStable<4 || $uxLen>41943040 || [/system resource get free-memory]<41943040) do={:error "snapshot or RAM limit"}
    :set uxStep "prepare verifier"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "-/verifying")
    /container mounts add list=uvpn-stream-verify src=/uvpn-upgrade/cache dst=/cache mode=ro
    :set uxMountA [:pick [/container mounts find where list="uvpn-stream-verify" and dst="/cache"] 0]
    /container mounts add list=uvpn-stream-verify src=/uvpn-upgrade/tools dst=/tools
    :set uxMountB [:pick [/container mounts find where list="uvpn-stream-verify" and dst="/tools"] 0]
    /container mounts add list=uvpn-stream-write src=/uvpn-upgrade/tools dst=/tools
    :set uxMountC [:pick [/container mounts find where list="uvpn-stream-write" and dst="/tools"] 0]
    :if ($uxStaged) do={
        /container add name=$uxTrial file=uvpn-stream-kit/helper.tar root-dir=uvpn-upgrade/verify layer-dir=uvpn-upgrade/helper-layers interface=$uxIface mountlists=uvpn-stream-verify dns=$uxDns start-on-boot=no logging=yes cmd=("prepare-" . $uxJob) memory-high=20971520 memory-max=29360128
    } else={
        :if ([:tostr [/container config get tmpdir]]!=$uxBeforeTmp || [:tostr [/container config get registry-url]]!=$uxBeforeReg) do={:error "registry changed"}
        :set uxTmpTouched true
        /container config set tmpdir=uvpn-upgrade
        :if ([:tostr [/container config get tmpdir]]!="/uvpn-upgrade") do={:error "RAM staging unavailable"}
        :if ([:len $uxBeforeReg]=0) do={
            :set uxRegistryTouched true
            /container config set registry-url=https://registry-1.docker.io
        }
        :for uxTry from=1 to=3 do={
            :if ([:tostr [/container config get tmpdir]]!="/uvpn-upgrade" || [/system resource get free-memory]<33554432) do={:error "retry not safe"}
            :set uxAttempts $uxTry
            /container add name=$uxTrial remote-image=$uxRegistryImage check-certificate=yes root-dir=uvpn-upgrade/verify layer-dir=uvpn-upgrade/helper-layers interface=$uxIface mountlists=uvpn-stream-verify dns=$uxDns start-on-boot=no logging=yes cmd=("prepare-" . $uxJob) memory-high=20971520 memory-max=29360128
            :set uxProbe [$uxOne service=$uxTrial path="/uvpn-upgrade/verify"]
            :if ([$uxExtract item=$uxProbe]) do={:break}
            :if ($uxTry=3 || [/container get $uxProbe "download/extract failed"]!=true) do={:error "loader download failed"}
            $uxRemove item=$uxProbe service=$uxTrial path="/uvpn-upgrade/verify"
            :set uxProbe
            :log warning "UvpnC stream: retrying helper download"
            :if ($uxTry=1) do={:delay 3s} else={:delay 8s}
        }
    }
    :set uxProbe [$uxOne service=$uxTrial path="/uvpn-upgrade/verify"]
    :if (![$uxExtract item=$uxProbe] || [/container get $uxProbe image-id]!=$uxHelper) do={:error "untrusted verifier"}
    $uxRestoreConfig reg=$uxRegistryTouched tmp=$uxTmpTouched prior=$uxBeforeTmp
    :set uxRegistryTouched false
    :set uxTmpTouched false
    :set uxStep "verify backup and Docker manifest"
    :local uxProof [$uxRun item=$uxProbe result="uvpn-upgrade/tools/verified.txt"]
    :if ([:len $uxProof]!=162 || [:pick $uxProof 0 98]!=($uxJob . "/" . $uxNew . "/") || [/file get [find where name=$uxFile] size]!=$uxLen) do={:error "invalid verification receipt"}
    :set uxBackup [:pick $uxProof 98 162]
    :if (!($uxBackup~"^[0-9a-f]+\$")) do={:error "bad backup ID"}
    $uxRemove item=$uxProbe service=$uxTrial path="/uvpn-upgrade/verify"
    :set uxProbe
    :if ([/system resource get free-memory]<33554432) do={:error "low RAM before switch"}
#%SWAP
    :if ([:tostr [/container get $uxOriginal layer-dir]]!=$uxLayerDir || [/container get $uxOriginal stopped]!=true) do={:error "old root changed"}
    :set uxKeep true
    $uxRemove item=$uxOriginal service=$uxService path=$uxRoot
    :set uxDeleted true
    :if ([:len $uxLayerPath]>0) do={
        :set uxStep "release private layer"
        :local uxOrphan [/file find where name=$uxLayerPath and type="container store"]
        :if ([:len $uxOrphan]=1) do={
            :if ([:len [/container find where layer-dir=$uxLayerDir]]>0 || [:len [/container layers find where layer-dir=$uxLayerDir]]>0 || [:len [/container find where interface=$uxIface]]>0 || [:tostr [/container config get layer-dir]]=$uxLayerDir) do={:error "layer still referenced"}
            /file remove $uxOrphan
        }
    }
    :for tick from=1 to=45 do={
        :delay 1s
        :if ([$uxFree path=$uxRoot]>=($uxFreeStart+$uxTargetBlocks)) do={:break}
    }
    :if ([$uxFree path=$uxRoot]<($uxFreeStart+$uxTargetBlocks)) do={:error "old space not released"}
    :set uxStep "create empty root"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "pulling")
    /container add name=$uxService file=uvpn-upgrade/tools/seed.tar root-dir=$uxRoot layer-dir=$uxLayerDir interface=$uxIface mountlists=uvpn-stream-write dns=$uxDns entrypoint=/tools/uv-install cmd=("stream-" . $uxJob) start-on-boot=no logging=yes memory-high=20971520 memory-max=29360128 comment=$uxNote
    :set uxCurrent [$uxOne service=$uxService path=$uxRoot]
    :if (![$uxExtract item=$uxCurrent] || [/container get $uxCurrent image-id]!=$uxSeed) do={:error "wrong seed"}
    :set uxStep "stream image"
    :local uxInstalled [$uxRun item=$uxCurrent result="uvpn-upgrade/tools/installed.txt"]
    :if ($uxInstalled!=($uxJob . "/" . $uxNew) || [/container get $uxCurrent image-id]!=$uxSeed) do={:error "incomplete stream"}
    :delay 3s
    :if ([$uxFree path=$uxRoot]<$uxFreeStart) do={:error "unexpected disk usage"}
    /container set $uxCurrent entrypoint=/bin/sh cmd=/usr/local/bin/@ENTRY@ mountlists=$uxGroup envlists=$uxGroup logging=$uxLog memory-high=$uxHigh memory-max=$uxHard
#%RESTORE
                /container add name=$uxService file=$uxFile root-dir=$uxRoot layer-dir=$uxLayerDir interface=$uxIface mountlists=$uxGroup envlists=$uxGroup dns=$uxDns logging=$uxLog memory-high=$uxHigh memory-max=$uxHard start-on-boot=no comment=$uxNote
#%PROBE_STOP
:if ([:typeof $uxProbe]="id") do={:do { $uxStop item=$uxProbe } on-error={:log warning "UvpnC stream: check verifier"}}
#%CLEAN_MOUNTS
:if (!$uxKeep) do={
    :foreach m in=($uxMountA,$uxMountB,$uxMountC) do={
        :if ([:typeof $m]="id") do={
            :do {
                :local uxList [:tostr [/container mounts get $m list]]
                :if (($uxList="uvpn-stream-verify" || $uxList="uvpn-stream-write") && [:tostr [/container mounts get $m src]]~"^/uvpn-upgrade/") do={/container mounts remove $m}
            } on-error={:log warning "UvpnC stream: check temporary mounts"}
        }
    }
}
