    # Only for a native, public Docker Hub job. This is the verified RAM copy
    # of the old panel, launched without the VPN or the persistent data mount.
    :if (!$uxPinned) do={
        :set uxStep "direct probe"
        :if ([:len [/container mounts find where list="uvpn-check-net"]]>0) do={:error "probe mount in use"}
        /file add name=uvpn-upgrade/probe type=directory
        /container mounts add list=uvpn-check-net src=/uvpn-upgrade/probe dst=/tmp
        :set uxCheckMount [:pick [/container mounts find where list="uvpn-check-net" and dst="/tmp" and src="/uvpn-upgrade/probe"] 0]
        :if ([:typeof $uxCheckMount]!="id") do={:error "missing probe mount"}
        /container set $uxProbe mountlists=uvpn-check-net envlists="" entrypoint=/usr/local/bin/uvpnc-lab cmd=("native-image-probe:@TAG@:" . $uxNew . ":" . $uxJob)
        /container start $uxProbe
        :delay 2s
        :for t from=1 to=42 do={
            :if ([/container get $uxProbe stopped]=true) do={:break}
            :delay 1s
        }
        :if ([/container get $uxProbe stopped]!=true) do={:error "registry timeout"}
        :local uxProof [/file find where name="uvpn-upgrade/probe/direct.txt"]
        :if ([:len $uxProof]!=1 || [/file get $uxProof contents]!=$uxJob) do={:error "registry unavailable without VPN"}
        :set uxStep "verify snapshot"
    }
