{
# Universal VPN Core 0.971b profile worker
# RouterOS owns the handoff so the transaction survives a stopped container.
# No command or path is taken from the request. The REST account retains its original rights.
/ip firewall address-list add list=uvpn-main-veth-request address=127.0.0.1 disabled=yes comment="idle"
/system script add name=uvpn-main-veth-change comment="uvpn-main: veth worker" policy=read,write,test,policy,sensitive source={
    :local wSlot [/ip firewall address-list find where list="uvpn-main-veth-request" and address="127.0.0.1" and disabled=yes]
    :if ([:len $wSlot] != 1) do={ :return false }
    :local wNote [:tostr [/ip firewall address-list get $wSlot comment]]
    :if (!($wNote ~ "^(manual|pending|running),")) do={ :return true }
    :if ([/system script job print count-only as-value where script=[:jobname]] > 1) do={ :return false }
    :local wFields [:toarray $wNote]
    :local wToken [:tostr ($wFields->1)]
    :if (([:len $wFields]!=20 && ([:len $wFields]!=21 || ($wFields->20)!="repair")) || [:len $wToken]!=16 || !($wToken ~ "^[a-f0-9]+\$")) do={ :error "Invalid VETH request" }
:local pfValid do={
    :if ([:typeof $1]!="array" || [:len $1]!=7) do={ :error "Invalid installation profile" }
    :foreach n in=$1 do={
        :local text [:tostr $n]
        :if ([:len $text]>31 || !($text~"^[a-zA-Z][a-zA-Z0-9._-]*\$") || ($text~"^(uvpn-guard-|uvpn-rc-)") || ($text~"^(none|all|true|false|yes|no|uvpn-main-management|uvpn-main-veth-request|uvpn-check-ram|uvpn-previous|uvpn-upgrade)\$")) do={ :error "Invalid name. Start with a letter, use 1-31 letters, digits, dot, dash or underscore" }
    }
    :if (($1->1)=($1->2) || [:convert ($1->6) transform=lc]="admin") do={ :error "Check bridge, VETH or REST username" }
    :return true
}
# Keep both profiles in the existing durable VETH request. Only the installed
    # environment and tagged RouterOS objects can authorize a switch.
    :local pfTo [:pick $wFields 6 13]
    :local pfFrom [:pick $wFields 13 20]
    :local pfA [$pfValid $pfFrom]
    :local pfB [$pfValid $pfTo]
    :local pfRepair ([:len $wFields]=21)
    :local pfReady $pfFrom
    :if ($pfRepair) do={ :set pfReady $pfTo }
    :local pfMonitor do={
        :local pf $1
        :local ending "\n"
        :if ([:typeof [:find $2 "\r\n"]]="num") do={ :set ending "\r\n" }
:local pfWatch ""
:set pfWatch ($pfWatch . "" . $ending)
:set pfWatch ($pfWatch . "        :local ugLease [/ip firewall address-list find where list=\"uvpn-guard-ok\" and comment=\"uvpn-guard/v1\" and dynamic=yes]" . $ending)
:set pfWatch ($pfWatch . "        :local ugProof [/ip firewall address-list find where list=\"uvpn-guard-proof\" and comment=\"uvpn-guard/v1\" and dynamic=yes]" . $ending)
:set pfWatch ($pfWatch . "        :local ugHealthy false" . $ending)
:set pfWatch ($pfWatch . "        :local ugMiss [/ip firewall address-list find where list=\"uvpn-guard-miss\" and comment=\"uvpn-guard/v1\" and dynamic=yes]" . $ending)
:set pfWatch ($pfWatch . "        :if (\$status=\"up\") do={" . $ending)
:set pfWatch ($pfWatch . "            :do {" . $ending)
:set pfWatch ($pfWatch . "                :local ugN [/tool netwatch find where name=\"uvpn-guard\" and comment=\"uvpn-guard/v1\"]" . $ending)
:set pfWatch ($pfWatch . "                :local ugVeth [/interface veth find where name=\"" . ($pf->1) . "\" and running=yes]" . $ending)
:set pfWatch ($pfWatch . "                :local ugIP [/tool netwatch get \$ugN dns-server]" . $ending)
:set pfWatch ($pfWatch . "                :local ugGW [/tool netwatch get \$ugN src-address]" . $ending)
:set pfWatch ($pfWatch . "                :local ugCIDR [:tostr [/interface veth get \$ugVeth address]]" . $ending)
:set pfWatch ($pfWatch . "                :if ([:toip [:pick \$ugCIDR 0 [:find \$ugCIDR \"/\"]]]=\$ugIP && [:len [/container find where name=\"" . ($pf->0) . "\" and running=yes and interface=\"" . ($pf->1) . "\"]]=1) do={" . $ending)
:set pfWatch ($pfWatch . "                    # RouterOS can still see the process while its data disk is gone." . $ending)
:set pfWatch ($pfWatch . "                    :local ugC [/container find where name=\"" . ($pf->0) . "\" and running=yes and interface=\"" . ($pf->1) . "\"]" . $ending)
:set pfWatch ($pfWatch . "                    :local ugMounts [:tostr [/container get \$ugC mountlists]]" . $ending)
:set pfWatch ($pfWatch . "                    :local ugDataMount [/container mounts find where list=\$ugMounts and dst=\"/etc/mihomo\"]" . $ending)
:set pfWatch ($pfWatch . "                    :if ([:len \$ugDataMount]!=1) do={:error \"Missing data mount\"}" . $ending)
:set pfWatch ($pfWatch . "                    :local ugPaths ([:tostr [/container get \$ugC root-dir]],[:tostr [/container mounts get \$ugDataMount src]],[:tostr [/container get \$ugC layer-dir]])" . $ending)
:set pfWatch ($pfWatch . "                    :local ugIndex 10" . $ending)
:set pfWatch ($pfWatch . "                    :local ugMatched 0" . $ending)
:set pfWatch ($pfWatch . "                    :foreach ugPath in=\$ugPaths do={" . $ending)
:set pfWatch ($pfWatch . "                        :set ugIndex (\$ugIndex+1)" . $ending)
:set pfWatch ($pfWatch . "                        :local ugP [:tostr \$ugPath]" . $ending)
:set pfWatch ($pfWatch . "                        :if ([:pick \$ugP 0 1]=\"/\") do={:set ugP [:pick \$ugP 1 [:len \$ugP]]}" . $ending)
:set pfWatch ($pfWatch . "                        :local ugSlash [:find \$ugP \"/\"]" . $ending)
:set pfWatch ($pfWatch . "                        :if ([:typeof \$ugSlash]=\"num\") do={" . $ending)
:set pfWatch ($pfWatch . "                            :local ugDisk [:pick \$ugP 0 \$ugSlash]" . $ending)
:set pfWatch ($pfWatch . "                            :if (\$ugDisk!=\"universal-vpn\" && \$ugDisk!=\"flash\") do={" . $ending)
:set pfWatch ($pfWatch . "                                :local ugID [/ip firewall address-list find where list=\"uvpn-guard-drive\" and disabled=yes and address=(\"127.0.0.\" . \$ugIndex)]" . $ending)
:set pfWatch ($pfWatch . "                                :if ([:len \$ugID]!=1) do={:error \"Unbound volume\"}" . $ending)
:set pfWatch ($pfWatch . "                                :local ugInfo [:toarray [/ip firewall address-list get \$ugID comment]]" . $ending)
:set pfWatch ($pfWatch . "                                :local ugUUID [:tostr (\$ugInfo->1)]" . $ending)
:set pfWatch ($pfWatch . "                                :if ((\$ugInfo->0)!=\"uvpn-guard/v1 disk\" || [:len \$ugUUID]<8) do={:error \"Invalid volume identity\"}" . $ending)
:set pfWatch ($pfWatch . "                                :local ugD [/disk find where fs-uuid=\$ugUUID and mounted=yes]" . $ending)
:set pfWatch ($pfWatch . "                                :if ([:len \$ugD]!=1 || [/disk get \$ugD mount-point]!=\$ugDisk || [/disk get \$ugD mount-read-only]=true) do={:error \"Storage missing, moved or read-only\"}" . $ending)
:set pfWatch ($pfWatch . "                                :set ugMatched (\$ugMatched+1)" . $ending)
:set pfWatch ($pfWatch . "                            }" . $ending)
:set pfWatch ($pfWatch . "                        }" . $ending)
:set pfWatch ($pfWatch . "                    }" . $ending)
:set pfWatch ($pfWatch . "                    :if (\$ugMatched!=[:len [/ip firewall address-list find where list=\"uvpn-guard-drive\"]]) do={:error \"Storage mapping changed\"}" . $ending)
:set pfWatch ($pfWatch . "                    :local ugFetch [/tool fetch url=(\"http://\" . \$ugIP . \":9091/api/native/upgrade-check\") src-address=\$ugGW output=user as-value idle-timeout=2s duration=3s]" . $ending)
:set pfWatch ($pfWatch . "                    :local ugResult [:deserialize from=json value=(\$ugFetch->\"data\")]" . $ending)
:set pfWatch ($pfWatch . "                    :set ugHealthy (((\$ugResult->\"ready\")=true) && ((\$ugResult->\"trial\")=false))" . $ending)
:set pfWatch ($pfWatch . "                }" . $ending)
:set pfWatch ($pfWatch . "            } on-error={:set ugHealthy false}" . $ending)
:set pfWatch ($pfWatch . "        }" . $ending)
:set pfWatch ($pfWatch . "        # Learn stable generation names only from the managed mark rules." . $ending)
:set pfWatch ($pfWatch . "        # During a two-generation transition retain the previous complete map." . $ending)
:set pfWatch ($pfWatch . "        :if (\$ugHealthy) do={" . $ending)
:set pfWatch ($pfWatch . "            :do {" . $ending)
:set pfWatch ($pfWatch . "                :local ugKey \"none\"" . $ending)
:set pfWatch ($pfWatch . "                :local ugFull false" . $ending)
:set pfWatch ($pfWatch . "                :local ugStable true" . $ending)
:set pfWatch ($pfWatch . "                :foreach ugRule in=[/ip firewall mangle find where action=mark-routing and !disabled and comment~\"^uvpn-main: rust clients \"] do={" . $ending)
:set pfWatch ($pfWatch . "                    :local ugTable [:tostr [/ip firewall mangle get \$ugRule new-routing-mark]]" . $ending)
:set pfWatch ($pfWatch . "                    :if (\$ugTable~\"^uvpn-rc-[0-9a-f]+\" && [:len \$ugTable]=20) do={" . $ending)
:set pfWatch ($pfWatch . "                        :if (\$ugKey!=\"none\" && \$ugKey!=\$ugTable) do={:set ugStable false}" . $ending)
:set pfWatch ($pfWatch . "                        :set ugKey \$ugTable" . $ending)
:set pfWatch ($pfWatch . "                        :if ([/ip firewall mangle get \$ugRule src-address-list]=\"" . ($pf->5) . "\" && [:len [:tostr [/ip firewall mangle get \$ugRule dst-address-list]]]=0) do={:set ugFull true}" . $ending)
:set pfWatch ($pfWatch . "                    }" . $ending)
:set pfWatch ($pfWatch . "                }" . $ending)
:set pfWatch ($pfWatch . "                :local ugSlot [/ip firewall address-list find where list=\"uvpn-guard-meta\" and address=\"127.0.0.1\" and disabled=yes and comment~\"^uvpn-guard/v1 scope \"]" . $ending)
:set pfWatch ($pfWatch . "                :local ugNew (\"uvpn-guard/v1 scope \" . \$ugKey . \"-\" . [:tostr \$ugFull])" . $ending)
:set pfWatch ($pfWatch . "                :if (\$ugStable && [:len \$ugSlot]=1 && [/ip firewall address-list get \$ugSlot comment]!=\$ugNew) do={" . $ending)
:set pfWatch ($pfWatch . "                    :foreach ugKind in={\"prefix\";\"full\";\"bypass\"} do={" . $ending)
:set pfWatch ($pfWatch . "                        :local ugSource (\$ugKey . \"-prefixes\")" . $ending)
:set pfWatch ($pfWatch . "                        :if (\$ugKind=\"full\") do={:set ugSource (\$ugKey . \"-vpn\")}" . $ending)
:set pfWatch ($pfWatch . "                        :if (\$ugKind=\"bypass\") do={:set ugSource (\$ugKey . \"-wan\")}" . $ending)
:set pfWatch ($pfWatch . "                        :local ugDest (\"uvpn-guard-\" . \$ugKind)" . $ending)
:set pfWatch ($pfWatch . "                        :local ugSet [:toarray \"\"]" . $ending)
:set pfWatch ($pfWatch . "                        :if (\$ugFull && \$ugKind=\"full\") do={" . $ending)
:set pfWatch ($pfWatch . "                            :set ugSet [:toarray \"0.0.0.0/0\"]" . $ending)
:set pfWatch ($pfWatch . "                        } else={" . $ending)
:set pfWatch ($pfWatch . "                            :if (\$ugKey!=\"none\") do={" . $ending)
:set pfWatch ($pfWatch . "                                :foreach ugSrc in=[/ip firewall address-list find where list=\$ugSource and !dynamic and !disabled and comment~\"^uvpn-main: rust clients \"] do={" . $ending)
:set pfWatch ($pfWatch . "                                    :set ugSet (\$ugSet,[:tostr [/ip firewall address-list get \$ugSrc address]])" . $ending)
:set pfWatch ($pfWatch . "                                }" . $ending)
:set pfWatch ($pfWatch . "                            }" . $ending)
:set pfWatch ($pfWatch . "                        }" . $ending)
:set pfWatch ($pfWatch . "                        :local ugWas [/ip firewall address-list find where list=\$ugDest and comment=\"uvpn-guard/v1\"]" . $ending)
:set pfWatch ($pfWatch . "                        :foreach ugA in=\$ugSet do={" . $ending)
:set pfWatch ($pfWatch . "                            :if ([:len [/ip firewall address-list find where list=\$ugDest and address=\$ugA and comment=\"uvpn-guard/v1\"]]=0) do={" . $ending)
:set pfWatch ($pfWatch . "                                /ip firewall address-list add list=\$ugDest address=\$ugA comment=\"uvpn-guard/v1\"" . $ending)
:set pfWatch ($pfWatch . "                            }" . $ending)
:set pfWatch ($pfWatch . "                        }" . $ending)
:set pfWatch ($pfWatch . "                        :foreach ugR in=\$ugWas do={" . $ending)
:set pfWatch ($pfWatch . "                            :local ugVal [:tostr [/ip firewall address-list get \$ugR address]]" . $ending)
:set pfWatch ($pfWatch . "                            :if (!(\$ugVal in \$ugSet)) do={/ip firewall address-list remove \$ugR}" . $ending)
:set pfWatch ($pfWatch . "                        }" . $ending)
:set pfWatch ($pfWatch . "                    }" . $ending)
:set pfWatch ($pfWatch . "                    /ip firewall address-list set \$ugSlot comment=\$ugNew" . $ending)
:set pfWatch ($pfWatch . "                }" . $ending)
:set pfWatch ($pfWatch . "            } on-error={:log warning \"UvpnC guard: scope snapshot unavailable\"}" . $ending)
:set pfWatch ($pfWatch . "        }" . $ending)
:set pfWatch ($pfWatch . "        :if (\$ugHealthy) do={" . $ending)
:set pfWatch ($pfWatch . "            :if ([:len \$ugMiss]>0) do={/ip firewall address-list remove \$ugMiss}" . $ending)
:set pfWatch ($pfWatch . "            :if ([:len \$ugLease]=1) do={" . $ending)
:set pfWatch ($pfWatch . "                /ip firewall address-list set \$ugLease timeout=17s" . $ending)
:set pfWatch ($pfWatch . "            } else={" . $ending)
:set pfWatch ($pfWatch . "                :if ([:len \$ugProof]=1) do={" . $ending)
:set pfWatch ($pfWatch . "                    /ip firewall address-list add list=uvpn-guard-ok address=0.0.0.0/0 timeout=17s comment=\"uvpn-guard/v1\"" . $ending)
:set pfWatch ($pfWatch . "                    /ip firewall address-list remove \$ugProof" . $ending)
:set pfWatch ($pfWatch . "                    :log info \"UvpnC guard: normal routing restored\"" . $ending)
:set pfWatch ($pfWatch . "                } else={" . $ending)
:set pfWatch ($pfWatch . "                    /ip firewall address-list add list=uvpn-guard-proof address=127.0.0.1 timeout=12s comment=\"uvpn-guard/v1\"" . $ending)
:set pfWatch ($pfWatch . "                }" . $ending)
:set pfWatch ($pfWatch . "            }" . $ending)
:set pfWatch ($pfWatch . "        } else={" . $ending)
:set pfWatch ($pfWatch . "            :if ([:len \$ugProof]>0) do={/ip firewall address-list remove \$ugProof}" . $ending)
:set pfWatch ($pfWatch . "            :if ([:len \$ugLease]=1) do={" . $ending)
:set pfWatch ($pfWatch . "                :if ([:len \$ugMiss]=1) do={" . $ending)
:set pfWatch ($pfWatch . "                    /ip firewall address-list remove \$ugLease" . $ending)
:set pfWatch ($pfWatch . "                    /ip firewall address-list remove \$ugMiss" . $ending)
:set pfWatch ($pfWatch . "                    :log warning \"UvpnC guard: emergency routing active\"" . $ending)
:set pfWatch ($pfWatch . "                } else={" . $ending)
:set pfWatch ($pfWatch . "                    /ip firewall address-list add list=uvpn-guard-miss address=127.0.0.1 timeout=9s comment=\"uvpn-guard/v1\"" . $ending)
:set pfWatch ($pfWatch . "                }" . $ending)
:set pfWatch ($pfWatch . "            }" . $ending)
:set pfWatch ($pfWatch . "        }" . $ending)
        # A braced Netwatch script retains the four spaces before its
        # closing brace. Compare all code bytes, preserving this layout.
        :if ([:pick $2 ([:len $2]-4) [:len $2]]="    ") do={ :set pfWatch ($pfWatch . "    ") }
        :return $pfWatch
    }
    :local pfInspect do={
        :local a $1
        :local b $2
        :local retry $3
        :local out [:toarray ""]
        :local tag "uvpn-main: base"
        :local profile [/container envs find where key="UVPNC_INSTALL_PROFILE"]
        :if ([:len $profile]!=1) do={ :error "Missing installation profile" }
        :local stored [:tostr [/container envs get $profile value]]
        :if ($repair) do={
            :if (!$sameNet || ($a->6)!=($b->6) || $stored!=[:serialize value=$b to=dsv delimiter=","]) do={ :error "Invalid name repair" }
        } else={
            :if ($stored!=[:serialize value=$a to=dsv delimiter=","] && (!$retry || $stored!=[:serialize value=$b to=dsv delimiter=","])) do={ :error "Stale installation profile" }
        }
        :set ($out->"repair") $repair
        :local guardId [/tool netwatch find where name="uvpn-guard" or comment~"^uvpn-guard/"]
        :local meta [/ip firewall address-list find where list="uvpn-guard-meta" and disabled=yes and address="127.0.0.1"]
        :if ([:len $guardId]>0 || [:len $meta]>0) do={
            :if (!$sameNet || [:len $guardId]!=1 || [:len $meta]!=1 || [/tool netwatch get $guardId comment]!="uvpn-guard/v1" || [/tool netwatch get $guardId name]!="uvpn-guard") do={ :error "Check guard before changing network" }
            :if (($a->5)!=($b->5) && [:len [/ip firewall address-list find where list="uvpn-guard-lock"]]>0) do={ :error "Protected LAN list" }
            :local actual [/tool netwatch get $guardId test-script]
            :local before [$monitor $a $actual]
            :local after [$monitor $b $actual]
            :if ($actual!=$before && ((!$retry && !$repair) || $actual!=$after)) do={ :error "Unexpected Netwatch script" }
            :if ($repair) do={ :set before $actual }
            :set ($out->"guard") [:pick $guardId 0]
            :set ($out->"before") $before
            :set ($out->"after") $after
            :set ($out->"target") [:tostr $b]
        }
        :local core [/container find where name=($a->0) or name=($b->0)]
        :local eth [/interface veth find where name=($a->1) or name=($b->1)]
        :local br [/interface bridge find where name=($a->2) or name=($b->2)]
        :local mt [/container mounts find where list=($a->3) or list=($b->3)]
        :local usr [/user find where name=($a->6) and group="uvpn-main-rest"]
        :local nextUser [/user find where name=($b->6)]
        :local marker ("uvpn-main: REST " . $4)
        :if (($a->6)!=($b->6) && [:len $nextUser]>0) do={
            :if (!$retry || [:len $nextUser]!=1 || [/user get $nextUser group]!="uvpn-main-rest" || [/user get $nextUser comment]!=$marker) do={ :error "REST name in use" }
            :if ([:len $usr]=0) do={ :set usr $nextUser }
        }
        :if ([:len $core]!=1 || [:len $eth]!=1 || [:len $br]!=1 || [:len $mt]!=1 || [:len $usr]!=1) do={ :error "Missing or occupied profile name" }
        :if ([:len [/interface find where name=($a->1) or name=($a->2) or name=($b->1) or name=($b->2)]]!=2 || ($a->1)=($b->2) || ($a->2)=($b->1)) do={ :error "Interface name conflict" }
        :local ve [/interface veth get $eth name]
        :local bn [/interface bridge get $br name]
        :if ([/interface veth get $eth comment]!=$tag || [/interface bridge get $br comment]!=$tag || [:tostr [/container get $core interface]]!=$ve || [:len [/container find where interface=$ve]]!=1) do={ :error "Profile interface conflict" }
        :if ([:len [/interface bridge port find where bridge=$bn]]!=1 || [:len [/interface bridge port find where bridge=$bn and interface=$ve and comment=$tag]]!=1) do={ :error "Bridge ownership changed" }
        :if ([/user get $usr group]!="uvpn-main-rest" || [/user get $usr disabled] || [/container mounts get $mt dst]!="/etc/mihomo" || [/container mounts get $mt mode]!="rw") do={ :error "Unexpected REST or mount owner" }
        :if (!$retry && ([/container mounts get $mt list]!=($a->3) || [/container envs get $profile list]!=($a->4))) do={ :error "List owner changed" }
        :local src [:tostr [/container mounts get $mt src]]
        :local root [:tostr [/container get $core root-dir]]
        :if (!($src~"^/([a-zA-Z0-9._-]+/)?universal-vpn/data(-[0-9][0-9][0-9][0-9]?[0-9]?[0-9]?)?\$") || ($src~"^/[.][.]?/")) do={ :error "Data path changed" }
        :local dataAt ([:find $src "/universal-vpn/data"]+15)
        :local prefix [:pick $src 0 $dataAt]
        :local suffix [:pick $src ($dataAt+4) [:len $src]]
        :if ([:pick $root 0 ($dataAt+6)]!=($prefix . "rootfs") || ([:len $suffix]>0 && $root!=($prefix . "rootfs" . $suffix))) do={ :error "Data slot changed" }
        :foreach c in=[/container find] do={
            :if ($c!=[:pick $core 0]) do={
                :foreach grp in=[/container get $c mountlists] do={ :if ($grp=($a->3) || $grp=($b->3)) do={ :error "Shared mount list" } }
                :foreach grp in=[/container get $c envlists] do={ :if ($grp=($a->4) || $grp=($b->4)) do={ :error "Shared environment list" } }
            }
        }
        :local envs [/container envs find where list=($a->4) or list=($b->4)]
        :foreach e in=$envs do={
            :local k [/container envs get $e key]
            :if (!$retry && [/container envs get $e list]!=($a->4)) do={ :error "Environment name in use" }
            :if ($k!="UVPNC_INSTALL_PROFILE" && $k!="UVPNC_VETH_CIDR" && $k!="UVPNC_VETH_GATEWAY" && $k!="MIHOMO_ROUTEROS_REST_PASSWORD" && $k!="MIHOMO_ROUTEROS_REST_CA" && $k!="UVPNC_WWW_SSL_SHA512" && $k!="GOGC") do={ :error "Unexpected environment key" }
            :if ($k="GOGC" && !([:tostr [/container envs get $e value]]~"^[0-9]+\$")) do={ :error "Unexpected GOGC value" }
            :if ([:len [/container envs find where (list=($a->4) or list=($b->4)) and key=$k]]!=1) do={ :error "Duplicate environment key" }
        }
        :foreach k in={"UVPNC_INSTALL_PROFILE";"UVPNC_VETH_CIDR";"UVPNC_VETH_GATEWAY";"MIHOMO_ROUTEROS_REST_PASSWORD";"MIHOMO_ROUTEROS_REST_CA"} do={
            :if ([:len [/container envs find where (list=($a->4) or list=($b->4)) and key=$k]]!=1) do={ :error "Incomplete profile" }
        }
        # A reboot may leave a partially renamed installation. Only accept
        # objects still bound to one of the two journaled configurations.
        :if ($retry) do={
            :local matches do={
                :if ([:tostr $1]!=[:tostr $2] && [:tostr $1]!=[:tostr $3]) do={ :error "Unrecognized recovery binding" }
            }
            :local address [/ip address find where (interface=$ve or interface=$bn) and comment=$tag]
            :local service [/ip service find where name="www-ssl" and certificate="uvpn-main-rest" and port=8443 and disabled=no]
            :if ([:len $address]!=1 || [:len $service]!=1) do={ :error "Missing recovery bindings" }
            $matches [/container get $core mountlists] ($a->3) ($b->3)
            $matches [/container get $core envlists] ($a->4) ($b->4)
            $matches [/interface veth get $eth address] ($oldNet->"cidr") ($newNet->"cidr")
            $matches [/interface veth get $eth gateway] ($oldNet->"gateway") ($newNet->"gateway")
            $matches [/ip address get $address address] ($oldNet->"bridge") ($newNet->"bridge")
            $matches [/ip service get $service available-from] (($oldNet->"ip") . "/32") (($newNet->"ip") . "/32")
            $matches [/user get $usr address] (($oldNet->"ip") . "/32") (($newNet->"ip") . "/32")
        }
        :set ($out->"core") [:pick $core 0]
        :set ($out->"eth") [:pick $eth 0]
        :set ($out->"br") [:pick $br 0]
        :set ($out->"mount") [:pick $mt 0]
        :set ($out->"usr") [:pick $usr 0]
        :set ($out->"marker") $marker
        :set ($out->"profile") [:pick $profile 0]
        :set ($out->"envs") $envs
        :local old ($a->5)
        :local new ($b->5)
        :if ($old!=$new) do={
            :local acl [/ip firewall address-list find where list=$old or list=$new]
            :foreach id in=$acl do={
                :local r [/ip firewall address-list get $id]
                :if ((!$retry && ($r->"list")=$new) || ($r->"dynamic") || !(($r->"comment")~"^uvpn-main: (base\$|client [0-9a-f]+ [|] |clients list marker\$)")) do={ :error "Unmanaged or occupied client list" }
            }
            :set ($out->"acl") $acl
            :local pfRows [/ip firewall filter find where src-address-list=$old or dst-address-list=$old or src-address-list=$new or dst-address-list=$new or src-address-list=("!" . $old) or dst-address-list=("!" . $old) or src-address-list=("!" . $new) or dst-address-list=("!" . $new) or address-list=$new or address-list=$old]
            :foreach id in=$pfRows do={
                :local r [/ip firewall filter get $id]
                :if ((!(($r->"comment")~"^uvpn-main: (base\$|routing\$|rust clients )") && ([:len $guardId]!=1 || ($r->"comment")!="uvpn-guard/v1 wan")) || [:len [:tostr ($r->"address-list")]]>0) do={ :error "Shared firewall list" }
                :foreach field in={"src-address-list";"dst-address-list"} do={
                    :local value ($r->$field)
                    :if ($value=("!" . $old) || $value=("!" . $new) || (!$retry && !$repair && $value=$new)) do={ :error "List reference conflict" }
                }
            }
            :set ($out->"filter") $pfRows
            :local pfRows [/ip firewall nat find where src-address-list=$old or dst-address-list=$old or src-address-list=$new or dst-address-list=$new or src-address-list=("!" . $old) or dst-address-list=("!" . $old) or src-address-list=("!" . $new) or dst-address-list=("!" . $new) or address-list=$new or address-list=$old]
            :foreach id in=$pfRows do={
                :local r [/ip firewall nat get $id]
                :if ((!(($r->"comment")~"^uvpn-main: (base\$|routing\$|rust clients )") && ([:len $guardId]!=1 || ($r->"comment")!="uvpn-guard/v1 dns")) || [:len [:tostr ($r->"address-list")]]>0) do={ :error "Shared firewall list" }
                :foreach field in={"src-address-list";"dst-address-list"} do={
                    :local value ($r->$field)
                    :if ($value=("!" . $old) || $value=("!" . $new) || (!$retry && !$repair && $value=$new)) do={ :error "List reference conflict" }
                }
            }
            :set ($out->"nat") $pfRows
            :local pfRows [/ip firewall mangle find where src-address-list=$old or dst-address-list=$old or src-address-list=$new or dst-address-list=$new or src-address-list=("!" . $old) or dst-address-list=("!" . $old) or src-address-list=("!" . $new) or dst-address-list=("!" . $new) or address-list=$new or address-list=$old]
            :foreach id in=$pfRows do={
                :local r [/ip firewall mangle get $id]
                :if ((!(($r->"comment")~"^uvpn-main: (base\$|routing\$|rust clients )") && ([:len $guardId]!=1 || ($r->"comment")!="uvpn-guard/v1 route")) || [:len [:tostr ($r->"address-list")]]>0) do={ :error "Shared firewall list" }
                :foreach field in={"src-address-list";"dst-address-list"} do={
                    :local value ($r->$field)
                    :if ($value=("!" . $old) || $value=("!" . $new) || (!$retry && !$repair && $value=$new)) do={ :error "List reference conflict" }
                }
            }
            :set ($out->"mangle") $pfRows
            :local pfRows [/ip firewall raw find where src-address-list=$old or dst-address-list=$old or src-address-list=$new or dst-address-list=$new or src-address-list=("!" . $old) or dst-address-list=("!" . $old) or src-address-list=("!" . $new) or dst-address-list=("!" . $new) or address-list=$new or address-list=$old]
            :foreach id in=$pfRows do={
                :local r [/ip firewall raw get $id]
                :if ((!(($r->"comment")~"^uvpn-main: (base\$|routing\$|rust clients )") && ([:len $guardId]!=1 || ($r->"comment")!="uvpn-guard/v1 raw")) || [:len [:tostr ($r->"address-list")]]>0) do={ :error "Shared firewall list" }
                :foreach field in={"src-address-list";"dst-address-list"} do={
                    :local value ($r->$field)
                    :if ($value=("!" . $old) || $value=("!" . $new) || (!$retry && !$repair && $value=$new)) do={ :error "List reference conflict" }
                }
            }
            :set ($out->"raw") $pfRows
        }
        :return $out
    }
    :local pfRename do={
        :local ids $1
        :local a $2
        :local b $3
        :if ([:tostr $a]=[:tostr $b]) do={ :return true }
        :if (($a->1)!=($b->1)) do={ /interface veth set ($ids->"eth") name=($b->1) }
        :if (($a->2)!=($b->2)) do={ /interface bridge set ($ids->"br") name=($b->2) }
        # RouterOS does not rename local accounts. Keep the previous login
        # until the replacement has proved access over the restricted VETH.
        :if (($a->6)!=($b->6)) do={
            :local login [/user find where name=($b->6)]
            :local original ($ids->"usr")
            :if ([:len $login]=0) do={
                :local keys [/container envs find where (list=($a->4) or list=($b->4)) and key="MIHOMO_ROUTEROS_REST_PASSWORD"]
                :if ([:len $keys]!=1 || [/user get $original group]!="uvpn-main-rest") do={ :error "REST ownership changed" }
                :local credential [/container envs get $keys value]
                :if ([:len $credential]<16) do={ :error "Missing REST credential" }
                /user add name=($b->6) group=uvpn-main-rest address=[/user get $original address] comment=($ids->"marker") password=$credential
            } else={
                :if ([:pick $login 0]!=$original || [/user get $original group]!="uvpn-main-rest") do={ :error "Unexpected REST login" }
            }
        }
        :if (($a->3)!=($b->3)) do={ /container mounts set ($ids->"mount") list=($b->3) }
        :if (($a->4)!=($b->4)) do={
            :foreach e in=($ids->"envs") do={ /container envs set $e list=($b->4) }
        }
        /container set ($ids->"core") name=($b->0) mountlists=($b->3) envlists=($b->4)
        :local old ($a->5)
        :local new ($b->5)
        :if ($old!=$new) do={
            :foreach id in=($ids->"acl") do={ /ip firewall address-list set $id list=$new }
            :foreach id in=($ids->"filter") do={
                :local r [/ip firewall filter get $id]
                :if (!(($r->"comment")~"^uvpn-main: (base\$|routing\$|rust clients )") && ([:typeof ($ids->"guard")]!="id" || ($r->"comment")!="uvpn-guard/v1 wan")) do={ :error "Rule changed" }
                :if (($r->"src-address-list")=$old) do={ /ip firewall filter set $id src-address-list=$new }
                :if (($r->"dst-address-list")=$old) do={ /ip firewall filter set $id dst-address-list=$new }
            }
            :foreach id in=($ids->"nat") do={
                :local r [/ip firewall nat get $id]
                :if (!(($r->"comment")~"^uvpn-main: (base\$|routing\$|rust clients )") && ([:typeof ($ids->"guard")]!="id" || ($r->"comment")!="uvpn-guard/v1 dns")) do={ :error "Rule changed" }
                :if (($r->"src-address-list")=$old) do={ /ip firewall nat set $id src-address-list=$new }
                :if (($r->"dst-address-list")=$old) do={ /ip firewall nat set $id dst-address-list=$new }
            }
            :foreach id in=($ids->"mangle") do={
                :local r [/ip firewall mangle get $id]
                :if (!(($r->"comment")~"^uvpn-main: (base\$|routing\$|rust clients )") && ([:typeof ($ids->"guard")]!="id" || ($r->"comment")!="uvpn-guard/v1 route")) do={ :error "Rule changed" }
                :if (($r->"src-address-list")=$old) do={ /ip firewall mangle set $id src-address-list=$new }
                :if (($r->"dst-address-list")=$old) do={ /ip firewall mangle set $id dst-address-list=$new }
            }
            :foreach id in=($ids->"raw") do={
                :local r [/ip firewall raw get $id]
                :if (!(($r->"comment")~"^uvpn-main: (base\$|routing\$|rust clients )") && ([:typeof ($ids->"guard")]!="id" || ($r->"comment")!="uvpn-guard/v1 raw")) do={ :error "Rule changed" }
                :if (($r->"src-address-list")=$old) do={ /ip firewall raw set $id src-address-list=$new }
                :if (($r->"dst-address-list")=$old) do={ /ip firewall raw set $id dst-address-list=$new }
            }
        }
        :if ([:typeof ($ids->"guard")]="id") do={
            :local entry ($ids->"guard")
            :local actual [/tool netwatch get $entry test-script]
            :if ($actual!=($ids->"before") && $actual!=($ids->"after")) do={ :error "Guard changed" }
            :local body ($ids->"before")
            :if ([:tostr $b]=($ids->"target")) do={ :set body ($ids->"after") }
            :if ($actual!=$body) do={ /tool netwatch set $entry test-script=$body }
        }
        :if (($ids->"repair")!=true) do={ /container envs set ($ids->"profile") value=[:serialize value=$b to=dsv delimiter=","] }
        :return true
    }
    :local pfFinish do={
        :local oldName ($1->6)
        :local newName ($2->6)
        :if ($oldName!=$newName) do={
            :local previous [/user find where name=$oldName]
            :local next [/user find where name=$newName and group="uvpn-main-rest" and disabled=no]
            :if ([:len $next]!=1) do={ :error "Missing verified REST user" }
            :if ([:len $previous]>0) do={
                :if ([:len $previous]!=1 || [/user get $previous group]!="uvpn-main-rest") do={ :error "Unexpected REST owner" }
                :if ($4="undo") do={
                    :if ([/user get $previous comment]!=($3->"marker")) do={ :error "Unconfirmed trial account" }
                } else={
                    :if ([:pick $previous 0]!=($3->"usr") || [/user get $next comment]!=($3->"marker")) do={ :error "Unconfirmed REST account" }
                }
                /user remove $previous
            }
        }
        :return true
    }
    :local wRetry (($wFields->0)="running")
    # A new request must fail before stopping the container if probes cannot run.
    # A running request keeps both address pairs for recovery when fetch is back.
    :if ([/system device-mode get fetch] != true) do={
        :if (!$wRetry && [/ip firewall address-list get $wSlot comment]=$wNote) do={
            /ip firewall address-list set $wSlot comment=("failed," . $wToken . ",fetch")
        }
        :error "VETH requires fetch=yes in device-mode. No network changes made."
    }
    :local wStarted $wRetry
    :local wCode "stale"
    :local wBase "uvpn-main: base"
    :local wOld
    :local wNew
:local validateVeth do={
    :local vOut {"ok"=false}
    :local vWhy "Use IPv4 or IPv4/prefix, prefix 8 to 30"
    :onerror vErr in={
        :local vText [:tostr $cidr]
        :local vG [:tostr $gw]
        :local vSlash [:find $vText "/"]
        :local vBits "24"
        :if ([:typeof $vSlash]="num") do={
            :set vBits [:pick $vText ($vSlash+1) [:len $vText]]
            :set vText [:pick $vText 0 $vSlash]
        }
        :local vP [:tonum $vBits]
        :local vIP [:toip $vText]
        :if ([:typeof $vIP]!="ip" || [:tostr $vIP]!=$vText || [:typeof $vP]!="num" || [:tostr $vP]!=$vBits || $vP<8 || $vP>30) do={ :error "cidr" }
        :local vMask (255.255.255.255 << (32-$vP))
        :local vLo ($vIP & $vMask)
        :local vHi ($vLo | (~$vMask))
        :set vWhy "The entire VETH subnet must be private (RFC1918)"
        :if (!(($vLo in 10.0.0.0/8 && $vHi in 10.0.0.0/8) || ($vLo in 172.16.0.0/12 && $vHi in 172.16.0.0/12) || ($vLo in 192.168.0.0/16 && $vHi in 192.168.0.0/16))) do={ :error "private" }
        :set vWhy "Use two different host addresses in the same subnet"
        :if ([:len $vG]=0) do={
            :set vG [:tostr ($vLo | 0.0.0.1)]
            :if ($vG=$vText) do={ :set vG [:tostr ($vLo | 0.0.0.2)] }
        }
        :local vGW [:toip $vG]
        :if ([:typeof $vGW]!="ip" || [:tostr $vGW]!=$vG || $vGW=$vIP || ($vGW & $vMask)!=$vLo || $vIP=$vLo || $vIP=$vHi || $vGW=$vLo || $vGW=$vHi) do={ :error "gateway" }
        :local vC ($vText . "/" . $vBits)
        :if ($shape != true) do={
        :local vHit do={
            :local vValues $1
            :if ([:typeof $vValues]!="array") do={ :set vValues [:toarray [:tostr $1]] }
            :foreach vPart in=$vValues do={
                :local vS [:tostr $vPart]
                :foreach vSep in={"%";"@"} do={
                    :local vCut [:find $vS $vSep]
                    :if ([:typeof $vCut]="num") do={ :set vS [:pick $vS 0 $vCut] }
                }
                :local vA [:toip $vS]
                :local vZ $vA
                :local vI [:find $vS "/"]
                :local vJ [:find $vS "-"]
                :if ([:typeof $vI]="num") do={
                    :local vN [:tonum [:pick $vS ($vI+1) [:len $vS]]]
                    :local vM 0.0.0.0
                    :if ($vN>0) do={ :set vM (255.255.255.255 << (32-$vN)) }
                    :set vA ([:toip [:pick $vS 0 $vI]] & $vM)
                    :set vZ ($vA | (~$vM))
                }
                :if ([:typeof $vJ]="num") do={
                    :set vA [:toip [:pick $vS 0 $vJ]]
                    :set vZ [:toip [:pick $vS ($vJ+1) [:len $vS]]]
                }
                :if ([:typeof $vA]="ip" && [:typeof $vZ]="ip" && $vA<=$3 && $vZ>=$2) do={ :return true }
            }
            :return false
        }
        :local vB ($pf->2)
        :local vTag "uvpn-main: base"
        :if ($owned && [:len [/interface bridge port find where bridge=($pf->2) and interface=($pf->1) and disabled=yes and comment=$vTag]]=1) do={ :set vB ($pf->1) }
        :local vOld ""
        :local vNet ""
        :local vBridge ""
        :local vSeen false
        :set vWhy "Conflicting or changed VETH address"
        :foreach vId in=[/interface veth find] do={
            :local vR [/interface veth get $vId]
            :local vList ($vR->"address")
            :if ($owned && ($vR->"name")=($pf->1)) do={
                :if ([:len $vList]!=1 || ($vR->"disabled") || ($vR->"comment")!=$vTag) do={ :error "veth" }
                :local vOC [:tostr ($vList->0)]
                :local vOG [:tostr ($vR->"gateway")]
                :local vI [:find $vOC "/"]
                :set vOld [:pick $vOC 0 $vI]
                :local vTail [:pick $vOC $vI [:len $vOC]]
                :set vBridge ($vOG . $vTail)
                :local vN [:tonum [:pick $vTail 1 [:len $vTail]]]
                :set vNet ([:tostr ([:toip $vOld] & (255.255.255.255 << (32-$vN)))] . $vTail)
                :local vOI [:tostr $oldip]
                :local vCheck [:tostr $oldgw]
                :if (([:len $vOI]>0 && $vOI!=$vOld && $vOI!=$vOC) || ([:len $vCheck]>0 && $vCheck!=$vOG && $vCheck!=$vBridge)) do={ :error "stale" }
                :if ($vC=$vOC && $vG=$vOG && $renaming!=true) do={ :error "unchanged" }
            } else={ :if ([$vHit $vList $vLo $vHi]) do={ :error "used" } }
        }
        :set vWhy "Conflicting or changed router address"
        :foreach vId in=[/ip address find] do={
            :local vR [/ip address get $vId]
            :if ($owned && ($vR->"interface")=$vB) do={
                :if ($vSeen || [:tostr ($vR->"address")]!=$vBridge || ($vR->"disabled") || ($vR->"comment")!=$vTag) do={ :error "bridge" }
                :set vSeen true
            } else={ :if ([$vHit ($vR->"address") $vLo $vHi]) do={ :error "ip" } }
        }
        :if ($owned && (!$vSeen || [:len $vOld]=0)) do={ :error "missing" }
        :set vWhy "Subnet overlaps a route"
        :foreach vId in=[/ip route find where dst-address!=0.0.0.0/0] do={
            :local vDst [:tostr [/ip route get $vId dst-address]]
            :if ([$vHit $vDst $vLo $vHi]) do={
                :if (!$owned || $vDst!=$vNet || ![/ip route get $vId dynamic] || [:tostr [/ip route get $vId gateway]]!=$vB) do={ :error "route" }
            }
        }
        :set vWhy "Subnet overlaps a DHCP lease or pool"
        :foreach vR in=[/ip dhcp-server lease print as-value proplist=address,active-address] do={
            :if ([$vHit ($vR->"address") $vLo $vHi] || [$vHit ($vR->"active-address") $vLo $vHi]) do={ :error "lease" }
        }
        :foreach vId in=[/ip pool find] do={
            :if ([$vHit [/ip pool get $vId ranges] $vLo $vHi]) do={ :error "pool" }
        }
        :set vWhy "Subnet overlaps an ARP entry"
        :foreach vR in=[/ip arp print as-value proplist=address,interface] do={
            :local vA ($vR->"address")
            :if ([$vHit $vA $vLo $vHi] && !($owned && ($vR->"interface")=$vB && [:tostr $vA]=$vOld)) do={ :error "arp" }
        }
        :set vWhy "Subnet overlaps a managed client list"
        :foreach vId in=[/ip firewall address-list find where list=($pf->5) or list="uvpn-main-management" or comment~"^uvpn-main: rust clients "] do={
            :if ([$vHit [/ip firewall address-list get $vId address] $vLo $vHi]) do={ :error "list" }
        }
        :set vWhy "Subnet contains a router DNS server"
        :if ([$vHit [/ip dns get servers] $vLo $vHi] || [$vHit [/ip dns get dynamic-servers] $vLo $vHi]) do={ :error "dns" }
        }
        :set vOut {"ok"=true;"cidr"=$vC;"ip"=$vText;"gateway"=$vG;"bridge"=($vG . "/" . $vBits);"network"=([:tostr $vLo] . "/" . $vBits)}
    } do={ :set vOut {"ok"=false;"error"=$vWhy} }
    :return $vOut
}
    # A reversible transition also handles partial work left by a power loss.
    :local wSwitch do={
        :local wFrom $1
        :local wTo $2
        :local wOldIP ($wFrom->"ip")
        :local wNext ($wTo->"ip")
        :local wRouter ($wTo->"gateway")
        :local wTag "uvpn-main: base"
        :local wId ($pIds->"core")
        :if ([:typeof $wId]!="id") do={ :error "Container ownership changed" }
        :if ([/container get $wId running]) do={ /container stop $wId }
        :local wLimit ([/system resource get uptime]+60s)
        :while ([/container get $wId stopped]!=true) do={
            :if ([/system resource get uptime]>=$wLimit) do={ :error "Container did not stop" }
            :delay 1s
        }
        :local done [$pRename $pIds $pBefore $pf]
        :local wIf [/interface veth find where name=($pf->1) and comment=$wTag]
        :local wLink ($pf->2)
        :if ([:len [/interface bridge port find where bridge=($pf->2) and interface=($pf->1) and disabled=yes and comment=$wTag]]=1) do={ :set wLink ($pf->1) }
        :local wBr [/ip address find where interface=$wLink and comment=$wTag]
        :if ([:len $wIf]!=1 || [:len $wBr]!=1) do={ :error "VETH resources changed" }
        :local wNetwork ($wTo->"network")
        /interface veth set $wIf address=($wTo->"cidr") gateway=$wRouter
        /ip address set $wBr address=($wTo->"bridge") network=[:pick $wNetwork 0 [:find $wNetwork "/"]]
        /container envs set [find where list=($pf->4) and key="UVPNC_VETH_CIDR"] value=($wTo->"cidr")
        /container envs set [find where list=($pf->4) and key="UVPNC_VETH_GATEWAY"] value=$wRouter
        /ip service set [find where name="www-ssl" and dynamic=no and certificate="uvpn-main-rest"] available-from=($wNext . "/32")
        /user set [find where name=($pf->6) and group="uvpn-main-rest"] address=($wNext . "/32")
        :foreach wF in=[/ip firewall filter find where comment=$wTag or comment="uvpn-main: routing" or comment~"^uvpn-main: rust clients "] do={
            :local wR [/ip firewall filter get $wF]
            :local wDst [:tostr ($wR->"dst-address")]
            :if (($wR->"chain")="input" && ($wR->"comment")=$wTag && ($wR->"in-interface")=$wLink && ($wR->"action")="accept") do={
                /ip firewall filter set $wF src-address=$wNext dst-address=$wRouter
            } else={
                :if ($wDst=$wOldIP || $wDst=($wOldIP . "/32")) do={ /ip firewall filter set $wF dst-address=$wNext }
                :if ($wDst=("!" . $wOldIP) || $wDst=("!" . $wOldIP . "/32")) do={ /ip firewall filter set $wF dst-address=("!" . $wNext) }
            }
        }
        :foreach wF in=[/ip firewall nat find where comment=$wTag or comment="uvpn-main: routing" or comment~"^uvpn-main: rust clients " or comment~"^uvpn-lab:client:"] do={
            :local wR [/ip firewall nat get $wF]
            :if (($wR->"chain")="srcnat" && ($wR->"comment")=$wTag && ($wR->"action")="masquerade") do={
                /ip firewall nat set $wF src-address=$wNext
            }
            :if (($wR->"chain")="dstnat" && ($wR->"action")="dst-nat" && [:tostr ($wR->"to-addresses")]=$wOldIP) do={
                /ip firewall nat set $wF to-addresses=$wNext
            }
        }
        :foreach wRoute in=[/ip route find where comment="uvpn-main: routing" or comment="uvpn-main: native route" or comment~"^uvpn-main: rust clients " or comment~"^uvpn-lab:client:"] do={
            :local wHop [:tostr [/ip route get $wRoute gateway]]
            :if ($wHop=$wOldIP) do={ /ip route set $wRoute gateway=$wNext }
            :if ($wHop=($wOldIP . "@main")) do={ /ip route set $wRoute gateway=($wNext . "@main") }
        }
        :foreach wRule in=[/routing rule find where table="uvpn-main-direct" and comment="uvpn-main: native return"] do={
            :local wSource [:tostr [/routing rule get $wRule src-address]]
            :if ($wSource=$wOldIP || $wSource=($wOldIP . "/32")) do={ /routing rule set $wRule src-address=($wNext . "/32") }
        }
        /container start $wId
        :return true
    }
    :local wReady do={
        :local wExpected $1
        :local wEndpoint ("http://" . ($wExpected->"ip") . ":9091/api/")
        :local wLimit ([/system resource get uptime]+100s)
        :while ([/system resource get uptime]<$wLimit) do={
            :delay 2s
            :do {
                :local wResp [/tool fetch url=($wEndpoint . "lab/status") src-address=($wExpected->"gateway") output=user as-value idle-timeout=5s]
                :local wState [:deserialize ($wResp->"data") from=json]
                :if (($wState->"status")="ready" && ($wState->"mihomo_count")=1) do={
                    :set wResp [/tool fetch url=($wEndpoint . "native/veth-health") src-address=($wExpected->"gateway") output=user as-value idle-timeout=8s]
                    :set wState [:deserialize ($wResp->"data") from=json options=json.no-string-conversion]
                    :if (($wState->"ok")=true && ($wState->"id")=$2 && ($wState->"profile_hash")=[:convert $3 from=raw to=hex transform=sha512] && ($wState->"cidr")=($wExpected->"cidr") && ($wState->"gateway")=($wExpected->"gateway")) do={ :return true }
                }
            } on-error={}
        }
        :return false
    }
    :local ids
    :local wOwned false
    :local pf $pfFrom
    :onerror wError in={
        :set wOld [$validateVeth pf=$pf cidr=($wFields->4) gw=($wFields->5) shape=true]
        :set wNew [$validateVeth pf=$pf cidr=($wFields->2) gw=($wFields->3) shape=true]
        :if (($wOld->"ok")!=true || ($wNew->"ok")!=true) do={ :error "Invalid VETH pair" }
        :set wCode "profile"
        :set ids [$pfInspect $pfFrom $pfTo $wRetry $wToken repair=$pfRepair monitor=$pfMonitor oldNet=$wOld newNet=$wNew sameNet=(($wFields->2)=($wFields->4) && ($wFields->3)=($wFields->5))]
        :set wCode "stale"
        :local wOldIP ($wOld->"ip")
        :local wNext ($wNew->"ip")
        :if ($wRetry) do={
            :set wOwned true
            :error "Interrupted profile change"
        }
        :local wId [/container find where interface=($pf->1)]
        :if ([:len $wId]!=1 || [/container get $wId name]!=($pf->0) || ([:tostr [/container get $wId envlists]]!=($pf->4) && (!$pfRepair || [:tostr [/container get $wId envlists]]!=($pfTo->4))) || ([:tostr [/container get $wId mountlists]]!=($pf->3) && (!$pfRepair || [:tostr [/container get $wId mountlists]]!=($pfTo->3)))) do={ :error "Unexpected container" }
        :if ([:len [/interface bridge find where name=($pf->2) and comment=$wBase]]!=1 || [:len [/interface bridge port find where bridge=($pf->2)]]!=1 || [:len [/interface bridge port find where bridge=($pf->2) and interface=($pf->1) and comment=$wBase]]!=1) do={ :error "Bridge ownership changed" }
        :local wIf [/interface veth find where name=($pf->1) and comment=$wBase]
        :local wLink ($pf->2)
        :if ([:len [/interface bridge port find where bridge=($pf->2) and interface=($pf->1) and disabled=yes and comment=$wBase]]=1) do={ :set wLink ($pf->1) }
        :local wBr [/ip address find where interface=$wLink and comment=$wBase]
        :local wEnv [/container envs find where list=($pf->4) and key="UVPNC_VETH_CIDR"]
        :local wGwEnv [/container envs find where list=($pf->4) and key="UVPNC_VETH_GATEWAY"]
        :if ([:len $wIf]!=1 || [:len $wBr]!=1 || [:len $wEnv]!=1 || [:len $wGwEnv]!=1) do={ :error "Missing VETH resources" }
        :local wRest [/ip service find where name="www-ssl" and dynamic=no and port=8443 and certificate="uvpn-main-rest" and disabled=no]
        :local wUser [/user find where name=($pf->6) and group="uvpn-main-rest" and disabled=no]
        :if ([:len $wRest]!=1 || [:len $wUser]!=1 || [:len [/certificate find where name="uvpn-main-rest" and common-name="uvpn-main-router.invalid"]]!=1) do={ :error "REST ownership changed" }
        :local wMatch do={
            :if ([:tostr $1]=[:tostr $2]) do={ :return true }
            :if ($4 && [:tostr $1]=[:tostr $3]) do={ :return true }
            :error "Managed address was modified outside the panel"
        }
        $wMatch [/interface veth get $wIf address] ($wOld->"cidr") ($wNew->"cidr") $wRetry
        $wMatch [/interface veth get $wIf gateway] ($wOld->"gateway") ($wNew->"gateway") $wRetry
        $wMatch [/ip address get $wBr address] ($wOld->"bridge") ($wNew->"bridge") $wRetry
        $wMatch [/container envs get $wEnv value] ($wOld->"cidr") ($wNew->"cidr") $wRetry
        $wMatch [/container envs get $wGwEnv value] ($wOld->"gateway") ($wNew->"gateway") $wRetry
        $wMatch [/ip service get $wRest available-from] ($wOldIP . "/32") ($wNext . "/32") $wRetry
        $wMatch [/user get $wUser address] ($wOldIP . "/32") ($wNext . "/32") $wRetry
        :set wOwned true
        :if ($wRetry) do={ :error "Interrupted change" }
        :if (![/container get $wId running]) do={ :error "Container stopped" }
        :set wCode "conflict"
        :local wCheck [$validateVeth pf=$pf cidr=($wNew->"cidr") gw=($wNew->"gateway") oldip=($wOld->"cidr") oldgw=($wOld->"gateway") owned=true renaming=([:tostr $pfFrom]!=[:tostr $pfTo])]
        :if (($wCheck->"ok")!=true) do={ :error "Address no longer available" }
        :if ([/ip firewall address-list get $wSlot comment]!=$wNote) do={ :error "Stale request" }
        /ip firewall address-list set $wSlot comment=("running," . [:pick $wNote ([:find $wNote ","]+1) [:len $wNote]])
        :set wStarted true
        $wSwitch $wOld $wNew pIds=$ids pBefore=$pfFrom pf=$pfTo pRename=$pfRename
        :if (![$wReady $wNew $wToken [:serialize value=$pfTo to=dsv delimiter=","]]) do={ :error "No panel/REST confirmation" }
        $pfFinish $pfFrom $pfTo $ids "commit"
        /ip firewall address-list set $wSlot comment=("applied," . $wToken)
        :log info ("Universal VPN Core VETH applied " . ($wNew->"cidr"))
    } do={
        :if ($wStarted) do={
            :set wCode "recovery"
            :if ($wOwned) do={
                :do {
                    $wSwitch $wNew $wOld pIds=$ids pBefore=$pfTo pf=$pfFrom pRename=$pfRename
                    :if ([$wReady $wOld $wToken [:serialize value=$pfReady to=dsv delimiter=","]]) do={ $pfFinish $pfTo $pfFrom $ids "undo"; :set wCode "rollback" }
                } on-error={}
            }
        }
        /ip firewall address-list set $wSlot comment=("failed," . $wToken . "," . $wCode)
        :log error ("Universal VPN Core VETH " . $wCode . ": " . $wError)
    }
}
:if ([/system device-mode get scheduler]) do={
    /system scheduler add name=uvpn-main-veth-change comment="uvpn-main: veth worker" interval=10s start-time=startup on-event=uvpn-main-veth-change policy=read,write,test,policy,sensitive
} else={
    :put "Scheduler disabled. Confirm VETH requests in the RouterOS terminal with /system script run uvpn-main-veth-change"
}
}
