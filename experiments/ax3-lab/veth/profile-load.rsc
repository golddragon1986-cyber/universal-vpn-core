:local pfRow [/container envs find where key="UVPNC_INSTALL_PROFILE"]
:if ([:len $pfRow]!=1) do={ :error "Missing or ambiguous UvpnC installation profile" }
:local pfRaw [:tostr [/container envs get $pfRow value]]
:local pf [:toarray $pfRaw]
:local pfChecked [$pfValid $pf]
:if ([:serialize value=$pf to=dsv delimiter=","]!=$pfRaw || [/container envs get $pfRow list]!=($pf->4)) do={ :error "UvpnC installation profile changed" }
