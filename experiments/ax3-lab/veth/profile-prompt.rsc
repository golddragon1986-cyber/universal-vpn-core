# Names are one-shot overrides. Keep them out of imported profiles and backups.
:global uvpnProfileNoPrompt
:global uvpnVethNoPrompt
:local pfSilent ($uvpnProfileNoPrompt=true || $uvpnVethNoPrompt=true)
:set uvpnProfileNoPrompt
:local pfAsk do={
    :local result [:tostr $1]
    :if ([:len $result]=0 && !$4) do={
        :onerror promptError in={
            :set result [:terminal/ask ($2 . " [Enter=" . $3 . ", 0 cancels]: ")]
        } do={ :error "Use an interactive terminal or set uvpnProfileNoPrompt=true" }
        :if ([:typeof $result]!="str") do={ :error "Set uvpnProfileNoPrompt=true for unattended setup" }
        :if ($result="0") do={ :error "Installation cancelled" }
    }
    :if ([:len $result]=0) do={ :return $3 }
    :return $result
}
#@PROFILE_NAMES@
:local pfChecked [$pfValid $pf]
:if ([:len [/container envs find where key="UVPNC_INSTALL_PROFILE"]]>0) do={ :error "Another UvpnC installation profile exists" }
