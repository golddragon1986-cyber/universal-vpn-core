        :local bypassTable [/routing table find where name="uvpn-main-direct"]
        :if ([:len $bypassTable] = 1) do={
            :foreach id in=[/ip route find where routing-table="uvpn-main-direct" and comment="uvpn-main: WAN bypass"] do={ /ip route remove $id }
            :if ([:len [/routing rule find where table="uvpn-main-direct"]] = 0 && [:len [/ip route find where routing-table="uvpn-main-direct"]] = 0) do={
                /routing table remove $bypassTable
            }
        }
