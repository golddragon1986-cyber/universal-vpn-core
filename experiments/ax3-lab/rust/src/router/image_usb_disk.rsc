# The mount name is user configurable. Resolve its hardware, including a partition's parent.
:local uxUsbDisk do={
    :if ($localRoot=true && $path~"^/(flash/)?universal-vpn/rootfs(-[0-9][0-9][0-9]?[0-9]?[0-9]?[0-9]?|-usb-a|-usb-b)?\$") do={:return "internal"}
    :if (!($path~"^/[a-zA-Z0-9._-]+/universal-vpn/rootfs(-[0-9][0-9][0-9]?[0-9]?[0-9]?[0-9]?|-usb-a|-usb-b)?\$") || $path~"/[.][.]?/") do={:return ""}
    :local loc [:pick $path 1 [:find $path "/" 1]]
    :if ($loc="flash") do={:return ""}
    :local matches [/disk find where mount-point=$loc and mounted=yes and mount-filesystem=yes]
    :if ([:len $matches]!=1) do={:return ""}
    :local vol [:pick $matches 0]
    :if ([/disk get $vol fs]!="ext4" || [/disk get $vol mount-read-only]!=false || [:typeof [/disk get $vol free]]!="num") do={:return ""}
    :local hw $vol
    :if ([/disk get $vol type]="partition") do={
        :local slotName [:tostr [/disk get $vol parent]]
        :local parents [/disk find where slot=$slotName and type="hardware"]
        :if ([:len $parents]!=1) do={:return ""}
        :set hw [:pick $parents 0]
    }
    :if ([/disk get $hw type]!="hardware" || !([:tostr [/disk get $hw interface]]~"^USB")) do={:return ""}
    :return $vol
}
