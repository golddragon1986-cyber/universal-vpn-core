{
# UvpnC 0.83b to 0.9b. Local, offline. Only the exact source image is accepted.
:local svc "universal-vpn-core"
:local primary "uvpn-main-veth"
:local grp "uvpn-main"
:local rel "universal-vpn"
:local tempName "uvpn-09-check"
:local oldName "uvpn-083-backup"
:local hold "uvpn-09-hold"
:local backupMount "uvpn-09-back"
:local trialMount "uvpn-09-copy"
:local ram "uvpn09ram"
:local tag "UvpnC 0.83 rollback"
:local action "rehearse"
:local rows {"99823c710fa3b2fe0e0be3ce5f19d9843ee55a78eb2463a82ac30a77f6256dc2"={"archive"="universal-vpn-core-armv7.tar";"target"="19425c74246e333bd5ca78d54066827195fcbc3f9d8ec4a64f4f68829bbf482c";"bytes"=29603840;"engine"="redirect-legacy";"space"=104857600;"memory"=50331648};"f0f8a1431c2dbb072024a09de2b4dab0300933db9e79870c22febe0a1e0ea069"={"archive"="universal-vpn-core-armv7-upx.tar";"target"="66637ec2f055bec8320633bfba5fe67a14ee62a2b0452dc105b2b6a53c8caaf4";"bytes"=20408320;"engine"="redirect-legacy";"space"=52428800;"memory"=104857600};"01bdfeb19649b14cee2843e2be11d212502e4b8c02f9d159200bc5aed48a6e51"={"archive"="universal-vpn-core-arm64.tar";"target"="0769ddfcb60f33badb76c4050a1de59958156b1470ccce67dd884c63bfe14e14";"bytes"=30228480;"engine"="redirect";"space"=104857600;"memory"=62914560};"54e32775a7b7d2aa2fc688bebe29397c63e5aab4af319868ea10e8d6c3cd05d5"={"archive"="universal-vpn-core-arm64-upx.tar";"target"="de205bb0e939726242fac5d6adf428feb8e77528b0d9204904694fbb20beef35";"bytes"=21944320;"engine"="redirect";"space"=52428800;"memory"=125829120}}
:local original [/container find where name=$svc and interface=$primary]
:if ([:len $original]!=1) do={ :error "Expected exactly one UvpnC instance" }
:local oldId [:pick $original 0]
:local prev [/container get $oldId image-id]
:local values ($rows->$prev)
:if ([:typeof $values]!="array") do={ :error "Unsupported image. Only original 0.83b images are supported" }
:local tarName ($values->"archive")
:local wanted ($values->"target")
:local tarSize ($values->"bytes")
:local engine ($values->"engine")
:local tarPath ($ram . "/" . $tarName)
:local root [:tostr [/container get $oldId root-dir]]
:if ([:pick $root 0 1]="/") do={ :set root [:pick $root 1 [:len $root]] }
:local home [:pick $root 0 ([:len $root]-7)]
:if (($root!=($home . "/rootfs")) || ([:typeof [:find $home ".."]]="num")) do={:error "Unexpected root-dir"}
:local diskFree 0
:if (($home=$rel) || ($home=("flash/" . $rel))) do={
 :set diskFree [/system resource get free-hdd-space]
} else={
 :foreach d in=[/disk find where mounted=yes and fs="ext4"] do={
  :if (($home=([/disk get $d mount-point]."/".$rel)) && ([/disk get $d mount-read-only]!=true)) do={:set diskFree [/disk get $d free]}
 }
}
:if ($diskFree=0) do={:error "Unknown volume"}
:local srcData ($home . "/data")
:local dstData ($home . "/data-09")
:local dstRoot ($home . "/rootfs-09")
:local marker ($home . "/upgrade-09.state")
:local srcPath ("/" . $srcData)
:local dstPath ("/" . $dstData)
:local vId [/interface veth find where name=$primary]
:if ([:len $vId]!=1) do={:error "VETH missing"}
:local gw [:tostr [/interface veth get $vId gateway]]
:local cidr [:tostr [/interface veth get $vId address]]
:local vip [:pick $cidr 0 [:find $cidr "/"]]
:if (([:typeof [:toip $vip]]!="ip") || ([:typeof [:toip $gw]]!="ip")) do={:error "Check IPv4 VETH"}
:local api ("http://".$vip.":9091/api/")
:local mounts [/container mounts find where list=$grp]
:if (([:len $mounts]!=1) || ([:tostr [/container mounts get $mounts src]]!=$srcPath) || ([:tostr [/container mounts get $mounts dst]]!="/etc/mihomo")) do={:error "Check data mount"}
:local binding [:pick $mounts 0]
:if (([:tostr [/container get $oldId mountlists]]!=$grp) || ([:tostr [/container get $oldId envlists]]!=$grp) || ([/container get $oldId privileged]=true)) do={:error "Expected dedicated unprivileged 0.83b installation"}
:if (([/container get $oldId running]!=true) || ([:len [/container find where interface=$primary]]!=1)) do={:error "Expected one running instance on VETH"}
:if (([:len [/container envs find where list=$grp and key="UVPNC_TCP_INGRESS"]]>0) || ([:len [/container envs find where list=$grp and key="UVPNC_COPY_083"]]>0)) do={:error "Unexpected overrides"}
:if (([:len [/container envs find where list=$grp and key="UVPNC_VETH_CIDR" and value=$cidr]]!=1) || ([:len [/container envs find where list=$grp and key="UVPNC_VETH_GATEWAY" and value=$gw]]!=1)) do={:error "VETH changed"}
:foreach c in=[/container find] do={
 :if ($c!=$oldId) do={
  :foreach m in=[/container get $c mountlists] do={:if ($m=$grp) do={:error "Shared mount list"}}
  :foreach e in=[/container get $c envlists] do={:if ($e=$grp) do={:error "Shared environment"}}
 }
}
:if (([:len [/container find where name=$tempName or name=$oldName]]!=0) || ([:len [/interface find where name=$hold]]!=0) || ([:len [/container mounts find where list=$backupMount or list=$trialMount]]!=0) || ([:len [/container envs find where list=$trialMount]]!=0)) do={:error "Upgrade slots already in use"}
:if ([:len [/file find where name=$marker or name=$dstData or name=$dstRoot]]>0) do={:error "Existing trial or journal, check recovery instructions"}
:if ([:len [/ip firewall address-list find where list="uvpn-main-veth-request" and comment~"^(manual|pending|running),"]]>0) do={:error "VETH change pending"}
:local boot [/container get $oldId start-on-boot]
:local dnsServer [/container get $oldId dns]
:local logger [/container get $oldId logging]
:local high [/container get $oldId memory-high]
:local hard [/container get $oldId memory-max]
:local checkApi do={
 :local ans [/tool fetch url=($url . "lab/status") src-address=$gateway output=user as-value idle-timeout=4s]
 :local status [:deserialize ($ans->"data") from=json]
 :if ((($status->"status")!="ready") || (($status->"standalone")!=true) || (($status->"mihomo_count")!=1)) do={:return false}
 :if ([:tostr $testNew]="true") do={
  :local health [/tool fetch url=($url . "native/upgrade-check") src-address=$gateway output=user as-value idle-timeout=4s]
  :local v [:deserialize ($health->"data") from=json]
  :if ((($v->"version")!="0.9b") || (($v->"ready")!=true) || ([:tostr ($v->"trial")]!=[:tostr $pending]) || (($v->"mode")!=$backend)) do={:return false}
 }
 :return true
}
:local waitStopped do={
 :local limit ([/system resource get uptime]+$period)
 :while ([/system resource get uptime]<$limit) do={
  :if ([:len [/container find where name=$itemName and stopped=yes]]=1) do={:return true}
  :delay 500ms
 }
 :return false
}
:if (![$checkApi url=$api gateway=$gw testNew=false]) do={ :error "0.83b is not ready" }
# Budget for a private copy even when the data volume exceeds the normal reserve.
:local dataBytes 0
:local prefix ($srcData . "/")
:foreach f in=[/file find] do={
 :if ([:pick [/file get $f name] 0 [:len $prefix]]=$prefix) do={
  :local bytes [/file get $f size]
  :if ([:typeof $bytes]="num") do={:set dataBytes ($dataBytes+$bytes)}
  :set dataBytes ($dataBytes+4096)
 }
}
:if ($diskFree<(($values->"space")+$dataBytes)) do={:error "Not enough space for both images and a private copy of data"}
:put ("0.83b -> 0.9b | ".$tarName." | ".$engine." | ".$home)
:if ($action="prepare") do={
 :if ([:len [/disk find where slot=$ram or mount-point=$ram]]>0) do={:error "Temporary disk already exists"}
 :if ([/system resource get free-memory]<($values->"memory")) do={:error "Insufficient free RAM for staging"}
 /disk add type=tmpfs slot=$ram tmpfs-max-size=32M smb-sharing=no media-sharing=no
 :put ("Copy verified ".$tarName." to ".$ram.", then run upgrade-083.rsc")
 :return true
}
:if (($action!="apply") && ($action!="rehearse")) do={:error "Unknown operation"}
:local drive [/disk find where slot=$ram and type=tmpfs and mount-point=$ram and mounted=yes]
:if (([:len $drive]!=1) || ([:len [/file find where name=$tarPath and size=$tarSize]]!=1)) do={:error "Place the correct TAR on the dedicated RAM disk"}
:if ([/system resource get free-memory]<(($values->"memory")-$tarSize)) do={:error "Insufficient free RAM for extraction"}
:local ramId [:pick $drive 0]
:foreach item in=[/file find] do={
 :local fn [/file get $item name]
 :if (([:pick $fn 0 ([:len $ram]+1)]=($ram."/")) && ($fn!=$tarPath)) do={:error "Unexpected file on RAM disk"}
}
:local oldBoot "no"
:if ($boot=true) do={:set oldBoot "yes"}
:local token ($prev.",".$wanted.",".$oldBoot)
:local newId
:local cut false
:local halt false
:local mark do={
 :local fileId [/file find where name=$path]
 :if ([:len $fileId]!=1) do={:error "Missing migration journal"}
 :local row ($sig.",".$phase)
 /file set $fileId contents=$row
 :if ([/file get $fileId contents]!=$row) do={:error "Journal failure"}
}
/file add name=$marker type=file
$mark path=$marker sig=$token phase="staging"
:onerror reason in={
 /container mounts add list=$trialMount src=$srcPath dst="/mnt/uvpnc-from-083" mode=ro
 /container mounts add list=$trialMount src=$dstPath dst=/etc/mihomo
 /container mounts add list=$backupMount src=$srcPath dst=/etc/mihomo
 /container envs add list=$trialMount key=UVPNC_COPY_083 value="1"
 /interface veth add name=$hold disabled=yes comment=$tag
 /container add name=$tempName file=$tarPath root-dir=$dstRoot interface=$primary mountlists=$trialMount envlists=$trialMount dns=$dnsServer logging=$logger start-on-boot=no memory-high=$high memory-max=$hard
 :if (![$waitStopped itemName=$tempName period=12m]) do={:error "Image extraction timeout"}
 :set newId [:pick [/container find where name=$tempName and interface=$primary and image-id=$wanted and stopped=yes] 0]
 :if ([:typeof $newId]!="id") do={:error "Target image mismatch"}
 :if (([/disk get $ramId mount-point]!=$ram) || ([:len [/container find where extracting=yes]]>0)) do={:error "RAM stage busy"}
 :put "Image checked, releasing RAM disk"
 :do { /disk remove $ramId } on-error={ :delay 1s }
 :delay 1s
 :if ([:len [/disk find where slot=$ram]]!=0) do={:error "RAM stage release failed"}
 :put "Rechecking source"
 :if (([/container get $oldId running]!=true) || ([/container get $oldId image-id]!=$prev) || ([:tostr [/interface veth get $vId address]]!=$cidr)) do={:error "Source changed"}
 $mark path=$marker sig=$token phase="copy"
 :set halt true
 /container stop $oldId
 :if (![$waitStopped itemName=$svc period=60s]) do={:error "Source did not stop"}
 :put "Copying and verifying stopped data volume"
 /container start $newId
 :delay 2s
 :if (![$waitStopped itemName=$tempName period=6m]) do={:error "Volume copy timeout"}
 :local copyNote ($dstData."/uvpnc-09-pending")
 :if ([:len [/file find where name=$copyNote and size=77]]!=1) do={:error "Volume copy failed or draft pending"}
 $mark path=$marker sig=$token phase="trial"
 :set cut true
 /container set $oldId name=$oldName mountlists=$backupMount
 /container mounts set $binding src=$dstPath
 /container set $newId name=$svc mountlists=$grp envlists=$grp
 :if (([:tostr [/container mounts get $binding src]]!=$dstPath) || ([:tostr [/container get $newId envlists]]!=$grp) || ([:tostr [/container get $newId mountlists]]!=$grp)) do={:error "Wrong candidate bindings"}
 /container start $newId
 :local limit ([/system resource get uptime]+2m)
 :local passes 0
 :while (($passes<3) && ([/system resource get uptime]<$limit)) do={
  :delay 2s
  :if ([/container get $newId stopped]=true) do={:error "New version stopped"}
  :local ready false
  :do {:set ready [$checkApi url=$api gateway=$gw testNew=true pending=true backend=$engine]} on-error={}
  :if ($ready=true) do={:set passes ($passes+1)} else={:set passes 0}
 }
 :if ($passes!=3) do={:error "Failed trial health checks"}
 :put "Trial ready: data, REDIRECT, GSO, core and selected channel checked"
 :if ($action="rehearse") do={:error "Rehearsal failure requested"}
 $mark path=$marker sig=$token phase="commit"
 :if ($boot=true) do={
  # On 7.25 setting start-on-boot on a running instance causes a restart.
  /container stop $newId
  :if (![$waitStopped itemName=$svc period=60s]) do={:error "Trial still running"}
  /container set $newId start-on-boot=yes
 }
 /container set $oldId start-on-boot=no interface=$hold
 :if ($boot=true) do={
  /container start $newId
  :local retryUntil ([/system resource get uptime]+2m)
  :local again false
  :while ((!$again) && ([/system resource get uptime]<$retryUntil)) do={
   :delay 2s
   :do {:set again [$checkApi url=$api gateway=$gw testNew=true pending=true backend=$engine]} on-error={}
  }
  :if (!$again) do={:error "Final startup failed"}
 }
 /container shell $newId cmd="/usr/local/bin/uvpnc-lab native-accept-083"
 :delay 2s
 :if (![$checkApi url=$api gateway=$gw testNew=true pending=false backend=$engine]) do={:error "Commit not confirmed"}
 $mark path=$marker sig=$token phase="done"
 :put "UPGRADE OK: 0.9b. Previous container and original data retained."
} do={
 :put ("Upgrade failed: ".$reason)
 :if ($halt) do={
  :if (([/container get $oldId image-id]!=$prev) || ([/container get $newId image-id]!=$wanted)) do={:error "Container identity changed. Check recovery."}
  :if ([/container get $newId running]=true) do={ /container stop $newId }
  :local badName [/container get $newId name]
  :if (![$waitStopped itemName=$badName period=60s]) do={:error "Candidate still running; refused second writer"}
  /container set $newId name=$tempName start-on-boot=no
  :if ($cut) do={
   /container mounts set $binding src=$srcPath
   /container set $oldId name=$svc mountlists=$grp interface=$primary
  }
  :if ([:tostr [/container mounts get $binding src]]!=$srcPath) do={:error "Original volume unavailable"}
  /container set $newId interface=$hold mountlists=$trialMount envlists=$trialMount
  /container set $oldId start-on-boot=$boot
  :if ([/container get $oldId running]!=true) do={/container start $oldId}
  :local deadline ([/system resource get uptime]+2m)
  :local healthy false
  :while ((!$healthy) && ([/system resource get uptime]<$deadline)) do={
   :delay 2s
   :do {:set healthy [$checkApi url=$api gateway=$gw testNew=false]} on-error={}
  }
  :if (!$healthy) do={:error "Check 0.83b after rollback"}
  $mark path=$marker sig=$token phase="restored"
  :put "ROLLBACK OK: original container and original data active"
 } else={
  $mark path=$marker sig=$token phase="aborted"
  :put "Old container was not stopped"
 }
 :error ("Upgrade not committed: ".$reason)
}
}
