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
#@MONITOR@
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
#@LAN_CHECK@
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
#@LAN_APPLY@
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
