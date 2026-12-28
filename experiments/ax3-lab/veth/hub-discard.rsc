# A failed or mismatched pull must not touch an existing installation.
:local hubDiscard do={
    :if ([:typeof $cid] = "id") do={
        :local actual [:tostr [/container get $cid root-dir]]
        :if ([/container get $cid name] != "universal-vpn-core" || [:tostr [/container get $cid interface]] != "uvpn-main-veth" || ($actual != $path && $actual != ("/" . $path))) do={ :error "Container identity changed" }
        :if ([/container get $cid stopped] != true && [/container get $cid "download/extract failed"] != true) do={ :error "Pull still active" }
        /container remove $cid
        :delay 1s
    }
    :if ([:typeof $vid] = "id" && [:len [/container find where interface="uvpn-main-veth"]] = 0) do={
        :if ([/interface veth get $vid name] = "uvpn-main-veth" && [/interface veth get $vid comment] = "uvpn-main: base") do={ /interface veth remove $vid }
    }
}
