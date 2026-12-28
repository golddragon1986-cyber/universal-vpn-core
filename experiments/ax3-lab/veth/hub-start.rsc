# Never trust a mutable tag when allowing the first start.
:if ([:len [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]] != 1 || [/container get $instance stopped] != true || [/container get $instance image-id] != $digest || [/container get $instance privileged] = true) do={ :error "Container changed before startup" }
:if ([:tostr [/container get $instance mountlists]] != "uvpn-main" || [:tostr [/container get $instance envlists]] != "uvpn-main") do={ :error "Wrong container bindings" }
:local enableFile ($base . "/02-enable-routing.rsc")
:if ([:convert [/file get [find where name=$enableFile] contents] from=raw to=hex transform=sha512] != ($stepHashes->"02-enable-routing.rsc")) do={ :error "Routing script changed" }
/container set $instance start-on-boot=yes
/container start $instance
/import file-name=$enableFile
:put ("Universal VPN Core " . $hubRelease . " from Docker Hub installed in " . $base)
:foreach localIp in=[:toarray $panelAddresses] do={ :put ("Panel from LAN: http://" . $localIp . ":19091/") }
}
