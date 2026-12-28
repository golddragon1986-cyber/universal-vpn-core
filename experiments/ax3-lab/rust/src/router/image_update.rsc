{
:local uxSlot [/ip firewall address-list find where list="uvpn-main-image-request" and address="192.0.2.92" and disabled=yes and dynamic=no]
:if ([:len $uxSlot]!=1) do={:error "invalid image slot"}
:local uxState [/ip firewall address-list get $uxSlot comment]
:local uxJob "@JOB@"
:local uxOld "@OLD@"
:local uxNew "@NEW@"
:local uxId [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
:if (([:len $uxId]!=1) || ([:tostr $uxState]~"/(starting|trial|restoring)")) do={:error "busy or ambiguous"}
:if (([/container get $uxId image-id]!=$uxOld) || (![/container get $uxId running]) || ([/container get $uxId privileged]) || ([:tostr [/container get $uxId mountlists]]!="uvpn-main") || ([:tostr [/container get $uxId envlists]]!="uvpn-main") || ([/container get $uxId root-dir]!="/usb1-part1/universal-vpn/rootfs-092")) do={:error "unexpected source"}
:local uxStop do={
 :if ([/container get $cid running]) do={/container stop $cid}
 :for ix from=1 to=30 do={
   :if ([/container get $cid stopped]) do={:return true}
   :delay 1s
 }
 :return false
}
:local uxWait do={
 :for ix from=1 to=180 do={
  :delay 1s
  :if (([/container get $cid stopped]) && ([/container get $cid image-id]=$wanted)) do={:return true}
  :if ([/container get $cid "download/extract failed"]=true) do={:return false}
 }
 :return false
}
:local uxReady do={
 :for ix from=1 to=95 do={
  :delay 1s
  :if (([/ip firewall address-list get $slot comment]=($expected . "-ok")) && [/container get $cid running]) do={:return true}
 }
 :return false
}
/ip firewall address-list set $uxSlot comment=($uxJob . "/starting")
:log info "UvpnC: image update accepted"
:delay 4s
:do {
 :if ([/container get $uxId image-id]!=$uxOld) do={:error "source changed"}
 :if (![$uxStop cid=$uxId]) do={:error "cannot stop"}
 /container repull $uxId @SOURCE@
 :if (![$uxWait cid=$uxId wanted=$uxNew]) do={:error "image failed"}
 /ip firewall address-list set $uxSlot comment=($uxJob . "/trial")
 /container start $uxId
 :if (![$uxReady cid=$uxId slot=$uxSlot expected=($uxJob . "/trial")]) do={:error "no confirmation"}
 /ip firewall address-list set $uxSlot comment=($uxJob . "/ready")
 :log info "UvpnC: new image confirmed"
} on-error={
 :log warning "UvpnC: new image not confirmed, restoring previous image"
 /ip firewall address-list set $uxSlot comment=($uxJob . "/restoring")
 :do {
  :if ([/container get $uxId running]) do={
    :if (![$uxStop cid=$uxId]) do={:error "cannot stop trial"}
  }
  /container repull $uxId file="usb1-part1/universal-vpn/images/@OLD@.tar"
  :if (![$uxWait cid=$uxId wanted=$uxOld]) do={:error "restore failed"}
  /container start $uxId
  :if (![$uxReady cid=$uxId slot=$uxSlot expected=($uxJob . "/restoring")]) do={:error "restore not confirmed"}
  /ip firewall address-list set $uxSlot comment=($uxJob . "/rollback")
  :log warning "UvpnC: previous image confirmed"
 } on-error={
  /ip firewall address-list set $uxSlot comment=($uxJob . "/failed")
  :log error "UvpnC: check container in WinBox"
 }
}
}
