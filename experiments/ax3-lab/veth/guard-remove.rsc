{
# Remove only the independent guard. This restores the original UvpnC policy.
:local ugOwner "uvpn-guard/v1"
:local ugWatch [/tool netwatch find where name="uvpn-guard" and comment=$ugOwner and type=dns]
:if ([:len $ugWatch]!=1) do={:error "Expected one UvpnC guard Netwatch entry"}
:local ugRoute [/ip firewall mangle find where comment="uvpn-guard/v1 route" and chain=prerouting and action=accept and in-interface-list=LAN and src-address-list="uvpn-main-lan" and dst-address-list="!uvpn-guard-ok"]
:local ugDNS [/ip firewall nat find where comment="uvpn-guard/v1 dns" and chain=dstnat and action=jump and jump-target="uvpn-guard-dns" and src-address-list="uvpn-main-lan"]
:local ugBlock [/ip firewall raw find where comment="uvpn-guard/v1 raw" and chain=prerouting and action=jump and jump-target="uvpn-guard-down" and src-address-list="uvpn-main-lan"]
:local ugWAN [/ip firewall filter find where comment="uvpn-guard/v1 wan" and chain=forward and action=jump and jump-target="uvpn-guard-wan" and src-address-list="uvpn-main-lan"]
:if ([:len $ugRoute]!=1 || [:len $ugDNS]!=1 || [:len $ugBlock]!=1 || [:len $ugWAN]!=1) do={:error "Guard hooks changed. Check ownership before removal"}
:if ([:len [/ip firewall nat find where chain="uvpn-guard-dns" and comment!=$ugOwner]]>0 || [:len [/ip firewall raw find where chain="uvpn-guard-down" and comment!=$ugOwner]]>0 || [:len [/ip firewall filter find where chain="uvpn-guard-wan" and comment!=$ugOwner]]>0) do={:error "Foreign rules in the guard chains"}
/tool netwatch disable $ugWatch
:delay 4s
/ip firewall mangle remove $ugRoute
/ip firewall nat remove $ugDNS
/ip firewall raw remove $ugBlock
/ip firewall filter remove $ugWAN
/ip firewall nat remove [find where chain="uvpn-guard-dns" and comment=$ugOwner]
/ip firewall filter remove [find where chain="uvpn-guard-wan" and comment=$ugOwner]
/ip firewall raw remove [find where chain="uvpn-guard-down" and comment=$ugOwner]
/ip firewall address-list remove [find where list~"^uvpn-guard-" and comment=$ugOwner]
/ip firewall address-list remove [find where list="uvpn-guard-meta" and disabled=yes and comment~"^uvpn-guard/v1 scope "]
/ip firewall address-list remove [find where list="uvpn-guard-drive" and disabled=yes and comment~"^uvpn-guard/v1 disk,"]
/tool netwatch remove $ugWatch
:put "UvpnC guard removed. Original routing is in effect."
}
