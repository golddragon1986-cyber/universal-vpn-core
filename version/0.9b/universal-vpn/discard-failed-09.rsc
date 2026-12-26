{
# Delete only a rejected side-by-side trial. The administrator must opt in explicitly.
:global uvpn09Discard
:if ($uvpn09Discard!="DISCARD-FAILED-09") do={:error "Set uvpn09Discard only after checking the restored 0.83b and backup"}
:set uvpn09Discard
:local svc "universal-vpn-core"
:local primary "uvpn-main-veth"
:local grp "uvpn-main"
:local rel "universal-vpn"
:local tempName "uvpn-09-check"
:local hold "uvpn-09-hold"
:local backupMount "uvpn-09-back"
:local trialMount "uvpn-09-copy"
:local tag "UvpnC 0.83 rollback"
:local rows {"99823c710fa3b2fe0e0be3ce5f19d9843ee55a78eb2463a82ac30a77f6256dc2"={"archive"="universal-vpn-core-armv7.tar";"target"="19425c74246e333bd5ca78d54066827195fcbc3f9d8ec4a64f4f68829bbf482c";"bytes"=29603840;"engine"="redirect-legacy";"space"=104857600;"memory"=50331648};"f0f8a1431c2dbb072024a09de2b4dab0300933db9e79870c22febe0a1e0ea069"={"archive"="universal-vpn-core-armv7-upx.tar";"target"="66637ec2f055bec8320633bfba5fe67a14ee62a2b0452dc105b2b6a53c8caaf4";"bytes"=20408320;"engine"="redirect-legacy";"space"=52428800;"memory"=104857600};"01bdfeb19649b14cee2843e2be11d212502e4b8c02f9d159200bc5aed48a6e51"={"archive"="universal-vpn-core-arm64.tar";"target"="0769ddfcb60f33badb76c4050a1de59958156b1470ccce67dd884c63bfe14e14";"bytes"=30228480;"engine"="redirect";"space"=104857600;"memory"=62914560};"54e32775a7b7d2aa2fc688bebe29397c63e5aab4af319868ea10e8d6c3cd05d5"={"archive"="universal-vpn-core-arm64-upx.tar";"target"="de205bb0e939726242fac5d6adf428feb8e77528b0d9204904694fbb20beef35";"bytes"=21944320;"engine"="redirect";"space"=52428800;"memory"=125829120}}
:local prior [/container find where name=$svc and interface=$primary and running=yes]
:if ([:len $prior]!=1) do={:error "Original not running"}
:local prev [/container get $prior image-id]
:local wanted (($rows->$prev)->"target")
:if ([:len $wanted]!=64) do={:error "Unknown original"}
:local root [:tostr [/container get $prior root-dir]]
:if ([:pick $root 0 1]="/") do={:set root [:pick $root 1 [:len $root]]}
:local home [:pick $root 0 ([:len $root]-7)]
:if (($root!=($home."/rootfs")) || ([:typeof [:find $home ".."]]="num")) do={:error "Unexpected root"}
:local valid (($home=$rel) || ($home=("flash/".$rel)))
:foreach d in=[/disk find where mounted=yes and fs="ext4"] do={
 :if ($home=([/disk get $d mount-point]."/".$rel)) do={:set valid true}
}
:if (!$valid) do={:error "Unknown disk"}
:local marker [/file find where name=($home."/upgrade-09.state")]
:local msg [/file get $marker contents]
:if (($msg!=($prev.",".$wanted.",yes,restored")) && ($msg!=($prev.",".$wanted.",no,restored"))) do={:error "Not a restored trial"}
:local bad [/container find where name=$tempName and interface=$hold and image-id=$wanted and stopped=yes]
:local dstPath ("/".$home."/data-09")
:local srcPath ("/".$home."/data")
:local trialRoot ("/".$home."/rootfs-09")
:if (([:len $bad]!=1) || ([:tostr [/container get $bad root-dir]]!=$trialRoot) || ([/container get $bad start-on-boot]=true) || ([:tostr [/container get $bad mountlists]]!=$trialMount) || ([:tostr [/container get $bad envlists]]!=$trialMount)) do={:error "Trial changed"}
:if (([:len [/interface veth find where name=$hold and comment=$tag]]!=1) || ([:len [/container mounts find where list=$grp and dst="/etc/mihomo" and src=$srcPath]]!=1) || ([:len [/container mounts find where list=$trialMount and src=$dstPath and dst="/etc/mihomo"]]!=1) || ([:len [/container mounts find where list=$trialMount and src=$srcPath and dst="/mnt/uvpnc-from-083"]]!=1) || ([:len [/container mounts find where list=$backupMount and src=$srcPath and dst="/etc/mihomo"]]!=1)) do={:error "Check trial ownership"}
:if (([:len [/container mounts find where list=$trialMount or list=$backupMount]]!=3) || ([:len [/container envs find where list=$trialMount]]!=1) || ([:len [/container envs find where list=$trialMount and key="UVPNC_COPY_083" and value="1"]]!=1)) do={:error "Additional entries found"}
:foreach c in=[/container find] do={
 :if ($c!=[:pick $bad 0]) do={
  :if ([/container get $c interface]=$hold) do={:error "Shared hold interface"}
  :foreach m in=[/container get $c mountlists] do={:if (($m=$trialMount) || ($m=$backupMount)) do={:error "Mount shared"}}
  :foreach e in=[/container get $c envlists] do={:if ($e=$trialMount) do={:error "Environment shared"}}
 }
}
:foreach m in=[/container mounts find] do={
 :local path [:tostr [/container mounts get $m src]]
 :if (([/container mounts get $m list]!=$trialMount) && (($path=$dstPath) || ([:pick $path 0 ([:len $dstPath]+1)]=($dstPath."/")) || ($path=$trialRoot) || ([:pick $path 0 ([:len $trialRoot]+1)]=($trialRoot."/")))) do={:error "Trial directories used elsewhere"}
}
/container remove $bad
:delay 2s
/container mounts remove [find where list=$trialMount or list=$backupMount]
/container envs remove [find where list=$trialMount and key="UVPNC_COPY_083"]
/interface veth remove [find where name=$hold and comment=$tag]
:local tmp [/file find where name=($home."/data-09") and type="directory"]
:if ([:len $tmp]=1) do={ /file remove $tmp }
:delay 2s
:if ([:len [/file find where name=($home."/rootfs-09") or name=($home."/data-09")]]>0) do={:error "Wait for disk cleanup. Journal retained."}
/file remove $marker
:put "RETRY READY: original 0.83b kept"
}
