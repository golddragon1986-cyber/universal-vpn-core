    /routing table add name=uvpn-main-direct fib comment=$tag
    # Return path for exported routes and explicit bypass clients only.
    :local defaults [/ip route find where dst-address="0.0.0.0/0" and routing-table="main" and active=yes]
    :local nextHop ""
    :if ([:len $defaults] = 1) do={
        :set nextHop [:tostr [/ip route get [:pick $defaults 0] immediate-gw]]
    }
    :if ([:len $nextHop] > 0 && !($nextHop ~ "[,;]") && !($nextHop ~ "uvpn-main-")) do={
        /ip route add dst-address=0.0.0.0/0 gateway=$nextHop routing-table=uvpn-main-direct comment="uvpn-main: WAN bypass"
    } else={
        :put "No unique main gateway. Configure a default route in uvpn-main-direct before exporting prefixes or using WAN bypass."
    }
