{
# Recover an interrupted handoff using only this pair's IDs, paths and journal.
:local svc "universal-vpn-core"
:local primary "uvpn-main-veth"
:local grp "uvpn-main"
:local rel "universal-vpn"
:local tempName "uvpn-09-check"
:local oldName "uvpn-083-backup"
:local hold "uvpn-09-hold"
:local backupMount "uvpn-09-back"
:local trialMount "uvpn-09-copy"
:local tag "UvpnC 0.83 rollback"
:local rows {"99823c710fa3b2fe0e0be3ce5f19d9843ee55a78eb2463a82ac30a77f6256dc2"={"archive"="universal-vpn-core-armv7.tar";"target"="19425c74246e333bd5ca78d54066827195fcbc3f9d8ec4a64f4f68829bbf482c";"bytes"=29603840;"engine"="redirect-legacy";"space"=104857600;"memory"=50331648};"f0f8a1431c2dbb072024a09de2b4dab0300933db9e79870c22febe0a1e0ea069"={"archive"="universal-vpn-core-armv7-upx.tar";"target"="66637ec2f055bec8320633bfba5fe67a14ee62a2b0452dc105b2b6a53c8caaf4";"bytes"=20408320;"engine"="redirect-legacy";"space"=52428800;"memory"=104857600};"01bdfeb19649b14cee2843e2be11d212502e4b8c02f9d159200bc5aed48a6e51"={"archive"="universal-vpn-core-arm64.tar";"target"="0769ddfcb60f33badb76c4050a1de59958156b1470ccce67dd884c63bfe14e14";"bytes"=30228480;"engine"="redirect";"space"=104857600;"memory"=62914560};"54e32775a7b7d2aa2fc688bebe29397c63e5aab4af319868ea10e8d6c3cd05d5"={"archive"="universal-vpn-core-arm64-upx.tar";"target"="de205bb0e939726242fac5d6adf428feb8e77528b0d9204904694fbb20beef35";"bytes"=21944320;"engine"="redirect";"space"=52428800;"memory"=125829120}}
:local prior
:local fresh
:foreach c in=[/container find] do={
 :local n [/container get $c name]
 :if (($n=$svc) || ($n=$tempName) || ($n=$oldName)) do={
  :if ([:typeof ($rows->([/container get $c image-id]))]="array") do={
   :if ([:typeof $prior]="id") do={:error "ambiguous source"}
   :set prior $c
  } else={
   :if ([:typeof $fresh]="id") do={:error "ambiguous candidate"}
   :set fresh $c
  }
 }
}
:if (([:typeof $prior]!="id") || ([:typeof $fresh]!="id")) do={:error "Missing source or candidate - check containers"}
:local prev [/container get $prior image-id]
:local wanted (($rows->$prev)->"target")
:local oldRoot [:tostr [/container get $prior root-dir]]
:if ([:pick $oldRoot 0 1]="/") do={:set oldRoot [:pick $oldRoot 1 [:len $oldRoot]]}
:local home [:pick $oldRoot 0 ([:len $oldRoot]-7)]
:if (($oldRoot!=($home."/rootfs")) || ([:pick $home ([:len $home]-[:len $rel]) [:len $home]]!=$rel)) do={:error "Unexpected original folder"}
:local newRoot [:tostr [/container get $fresh root-dir]]
:if (([/container get $fresh image-id]!=$wanted) || (($newRoot!=("/".$home."/rootfs-09")) && ($newRoot!=($home."/rootfs-09")))) do={:error "Unexpected target image"}
:local marker ($home."/upgrade-09.state")
:local text [/file get [find where name=$marker] contents]
:local fields [:toarray $text]
:if (([:len $fields]!=4) || (($fields->0)!=$prev) || (($fields->1)!=$wanted)) do={:error "Invalid journal"}
:if (!(($fields->3)~"^(copy|trial|commit)\$")) do={:error "No interrupted switch to recover"}
:local boot (($fields->2)="yes")
:local bind [/container mounts find where list=$grp and dst="/etc/mihomo"]
:local srcPath ("/".$home."/data")
:local dstPath ("/".$home."/data-09")
:if (([:len $bind]!=1) || ([:len [/container mounts find where list=$backupMount and src=$srcPath and dst="/etc/mihomo"]]!=1) || ([:len [/interface veth find where name=$hold and comment=$tag]]!=1)) do={:error "Missing rollback bindings"}
:if (([/container mounts get $bind src]!=$srcPath) && ([/container mounts get $bind src]!=$dstPath)) do={:error "Mount changed"}
:if ([/container get $fresh running]=true) do={/container stop $fresh}
:local untilTime ([/system resource get uptime]+60s)
:while ([/container get $fresh stopped]!=true) do={
 :if ([/system resource get uptime]>$untilTime) do={:error "Candidate still running"}
 :delay 1s
}
 /container set $fresh name=$tempName start-on-boot=no
:if ([/container get $prior running]=true) do={/container stop $prior}
:set untilTime ([/system resource get uptime]+60s)
:while ([/container get $prior stopped]!=true) do={
 :if ([/system resource get uptime]>$untilTime) do={:error "Source still running"}
 :delay 1s
}
 /container mounts set $bind src=$srcPath
 /container set $prior name=$svc mountlists=$grp interface=$primary start-on-boot=$boot
 /container set $fresh interface=$hold mountlists=$trialMount envlists=$trialMount
 /container start $prior
:local cidr [:tostr [/interface veth get [find where name=$primary] address]]
:local endpoint ("http://".[:pick $cidr 0 [:find $cidr "/"]].":9091/api/lab/status")
:set untilTime ([/system resource get uptime]+2m)
:local ok false
:while ((!$ok) && ([/system resource get uptime]<$untilTime)) do={
 :delay 2s
 :do {
  :local result [/tool fetch url=$endpoint output=user as-value idle-timeout=5s]
  :local health [:deserialize ($result->"data") from=json]
  :set ok ((($health->"status")="ready") && (($health->"mihomo_count")=1))
 } on-error={}
}
:if (!$ok) do={:error "Source started, check readiness"}
/file set [find where name=$marker] contents=($prev.",".$wanted.",".($fields->2).",restored")
:put "RECOVERED 0.83b, original volume retained"
}
