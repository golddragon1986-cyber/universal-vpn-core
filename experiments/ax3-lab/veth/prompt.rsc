# One-shot input. No user-supplied value becomes executable RouterOS code.
:global uvpnVethAddress
:global uvpnVethGateway
:global uvpnVethNoPrompt
:local vRequest [:tostr $uvpnVethAddress]
:local vRequestedGw [:tostr $uvpnVethGateway]
:local vQuiet ($uvpnVethNoPrompt = true)
:set uvpnVethAddress
:set uvpnVethGateway
:set uvpnVethNoPrompt
:if ([:len $vRequest] = 0) do={ :set vRequest "172.31.41.2/24" }
:local vResult [$validateVeth cidr=$vRequest gw=$vRequestedGw owned=false]
:while (($vResult->"ok") != true) do={
    :put ("VETH: " . ($vResult->"error") . ". Choose another container address.")
    :if ($vQuiet) do={ :error "Set uvpnVethAddress and optionally uvpnVethGateway before import" }
    :onerror vInputError in={
        :set vRequest [:terminal/ask "New container IPv4/prefix (e.g. 10.77.88.2/24, empty cancels): "]
    } do={ :error "No interactive terminal. Set uvpnVethAddress and import again." }
    :if ([:len [:tostr $vRequest]] = 0) do={ :error "VETH setup cancelled" }
    :set vRequestedGw [:terminal/ask "Router IPv4 in this subnet (Enter for automatic gateway): "]
    :set vResult [$validateVeth cidr=$vRequest gw=$vRequestedGw owned=false]
}
:local vCidr ($vResult->"cidr")
:local vBridge ($vResult->"bridge")
:local vIp ($vResult->"ip")
:local vGw ($vResult->"gateway")
:local vNet ($vResult->"network")
:put ("VETH " . $vCidr . " | RouterOS " . $vGw . " | network " . $vNet)
