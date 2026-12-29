{
:local uxAudit do={
    :if ([:len [/container find where name="uvpn-usb-next" or name="uvpn-usb-previous" or name="uvpn-check-ram"]]>0) do={:return "IMG_LEFTOVER"}
    :if ([:len [/disk find where slot="uvpn-upgrade" or mount-point="uvpn-upgrade"]]>0 || [:len [/file find where name="uvpn-upgrade"]]>0 || [:tostr [/container config get tmpdir]]~"^/?uvpn-upgrade") do={:return "IMG_RECEIPT"}
    :local items [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
    :if ([:len $items]!=1 || [:len [/container find where name="universal-vpn-core"]]!=1) do={:return "IMG_HOST"}
    :local item [:pick $items 0]
    :if ([:len [/container find where interface="uvpn-main-veth"]]!=1 || [:tostr [/container get $item mountlists]]!="uvpn-main" || [:tostr [/container get $item envlists]]!="uvpn-main" || [/container get $item privileged] || [:len [/container get $item dns]]=0) do={:return "ROS_BINDINGS"}
    :local data [/container mounts find where list="uvpn-main" and dst="/etc/mihomo" and mode=rw]
    :if ([:len $data]!=1) do={:return "ROS_LAYOUT"}
    :local rootPath [:tostr [/container get $item root-dir]]
    :if (!($rootPath~"^/([a-zA-Z0-9._-]+/)?universal-vpn/rootfs(-[0-9][0-9][0-9]?[0-9]?[0-9]?[0-9]?|-usb-a|-usb-b)?\$") || $rootPath~"/[.][.]?/") do={:return "ROS_LAYOUT"}
    :local basePath [:pick $rootPath 0 [:find $rootPath "/rootfs"]]
    :local volume [:tostr [/container mounts get $data src]]
    :local dataLeaf [:pick $volume ([:len $basePath]+1) [:len $volume]]
    :if ($volume!=($basePath . "/" . $dataLeaf) || !($dataLeaf~"^data(-[0-9][0-9][0-9]?[0-9]?[0-9]?[0-9]?)?\$")) do={:return "ROS_LAYOUT"}
    :foreach c in=[/container find] do={:if ([/container get $c "downloading/extracting"]=true) do={:return "UPD_BUSY"}}
    :if ([/system resource get free-memory]<33554432) do={:return "IMG_RAM"}
    :return "LOCAL_OK"
}
:put [$uxAudit]
}
