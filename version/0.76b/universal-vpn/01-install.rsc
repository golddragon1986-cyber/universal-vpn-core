{
# Universal VPN Core 0.76b. Clean installation only. No in-place upgrade.
:local lan "LAN"
:local clients "uvpn-main-lan"
:local tag "uvpn-main: base"
:local arch [/system resource get architecture-name]
:local model "armv7"
:local minimum 167772160
:if ($arch = "arm64") do={ :set model "arm64"; :set minimum 201326592 } else={
    :if ($arch != "arm") do={ :error "ARM or ARM64 RouterOS required" }
}
:if ([/system device-mode get container] != true) do={ :error "Enable container device-mode first" }
:local plain ("universal-vpn-core-" . $model . ".tar")
:local packed ("universal-vpn-core-" . $model . "-upx.tar")
:local digests {"universal-vpn-core-armv7.tar"="ca247850e2514c863a35470c641abc0a423cc1bf303c7e3943a8996182568dd1";"universal-vpn-core-armv7-upx.tar"="2a5c048f2a9206788bc4f3ff204f2c10483b9f88d821be7e614295034aee9b44";"universal-vpn-core-arm64.tar"="59f41e1949514a60779a91078d4ce148d3df780c24f160efa0b93a764c985d5e";"universal-vpn-core-arm64-upx.tar"="d86a49ad548cfd65439b372d4daae58b87b3438e7f5e0a1a750e3545dbaa9b08"}
# UPX archives must be staged on the dedicated RAM disk. Keep the
# installation marker, config, scripts and rootfs on persistent storage.
:local ramSlot "uvpn076ram"
:local staged ($ramSlot . "/" . $packed)
:local upx ([:len [/file find where name=$staged]] = 1)
:if ($upx) do={
    :if ([:len [/disk find where slot=$ramSlot and type="tmpfs" and mount-point=$ramSlot]] != 1) do={ :error "Expected a mounted uvpn076ram tmpfs" }
    :local packedBytes 20162560
    # The bootstrap leaves 1 MiB for the scripts on persistent storage.
    :set minimum 49283072
    :local stageRam 67108864
    :if ($arch = "arm64") do={
        :set minimum 83886080
        :set packedBytes 21739520
        :set stageRam 134217728
    }
    :if ([/file get [find where name=$staged] size] != $packedBytes) do={ :error "Invalid 0.76b UPX TAR size" }
    :if ([/system resource get free-memory] < $stageRam) do={
        :error ("Need " . ($stageRam / 1048576) . " MiB of free RAM after staging UPX")
    }
}
:local internal "universal-vpn"
:if ([:len [/file find where name="flash"]] > 0) do={ :set internal "flash/universal-vpn" }
:local candidates [:toarray ""]
:set ($candidates->$internal) ([/system resource get free-hdd-space] >= $minimum)
:foreach disk in=[/disk find where mount-filesystem=yes] do={
    :local mount [/disk get $disk mount-point]
    :if ([:len $mount] > 0 && $mount != "flash") do={
        :local folder ($mount . "/universal-vpn")
        :set ($candidates->$folder) ([/disk get $disk fs] = "ext4" && [/disk get $disk mount-read-only] = false && [/disk get $disk free] >= $minimum)
    }
}
:local image ""
:local base ""
:local digest ""
:local writable false
:foreach folder,usable in=$candidates do={
    :foreach suffix in={"rootfs";"data";"universal-vpn.install-marker"} do={
        :if ([:len [/file find where name=($folder . "/" . $suffix)]] > 0) do={
            :error ("Clean install only. Existing data or marker in " . $folder . ". Back up and remove the previous version using its own uninstaller.")
        }
    }
    :if ([:len [/file find where name=($folder . "/" . $packed)]] > 0) do={ :error "Upload the UPX TAR to uvpn076ram, not to the installation folder" }
    :local item ($folder . "/" . $plain)
    :local hasPlain ([:len [/file find where name=$item]] = 1)
    :if ($upx && $hasPlain) do={ :error "Found both a plain and a staged UPX TAR" }
    :if ($hasPlain || ($upx && [:len [/file find where name=($folder . "/01-install.rsc")]] = 1)) do={
        :if ([:len $base] > 0) do={ :error "Multiple installation folders. Keep one target only." }
        :set base $folder
        :set writable $usable
        :if ($upx) do={
            :set image $staged
            :set digest ($digests->$packed)
        } else={
            :set image $item
            :set digest ($digests->$plain)
        }
    }
}
:if ([:len $image] = 0) do={ :error ("Place " . $plain . " with the scripts, or " . $packed . " on uvpn076ram and 01-install.rsc in the target folder") }
:if ([:len $digest] != 64) do={ :error "Use the 0.76b installation script" }
:if (!$writable) do={ :error ("Need " . $minimum . " free bytes after upload on internal storage or a writable ext4 disk") }
:local root ($base . "/rootfs")
:local data ($base . "/data")
:local marker ($base . "/universal-vpn.install-marker")
:if ([:len [/interface list member find where list=$lan and disabled=no]] = 0 || [:len [/interface list find where name="WAN"]] != 1) do={ :error "LAN members and WAN interface list required" }
:if ([:len [/container find where name="universal-vpn-core" or interface="uvpn-main-veth"]] > 0 || [:len [/interface find where name="uvpn-main-veth" or name="uvpn-main-br"]] > 0) do={ :error "Existing container or interface. In-place upgrades are not supported." }
:if ([:len [/container mounts find where list="uvpn-main"]] > 0 || [:len [/container envs find where list="uvpn-main"]] > 0) do={ :error "Existing mount or environment list. Clean installation only." }
:foreach id in=[/container find] do={
    :foreach group in=[/container get $id mountlists] do={ :if ($group = "uvpn-main") do={ :error "Mount list already in use" } }
    :foreach group in=[/container get $id envlists] do={ :if ($group = "uvpn-main") do={ :error "Environment list already in use" } }
}
:foreach id in=[/container mounts find] do={
    :local source [:tostr [/container mounts get $id src]]
    :if ([:pick $source 0 1] = "/") do={ :set source [:pick $source 1 [:len $source]] }
    :if ($source = $base || [:pick $source 0 ([:len $base] + 1)] = ($base . "/")) do={ :error "Installation folder already mounted" }
}
:if ([:len [/ip route find where dst-address="172.31.41.0/24" or dst-address="198.18.0.0/16"]] > 0) do={ :error "Service or Fake-IP network already in use" }
:if ([:len [/ip firewall filter find where comment~"^uvpn-main: " or chain="uvpn-main-in" or jump-target="uvpn-main-in"]] > 0 || [:len [/ip firewall nat find where comment~"^uvpn-main: "]] > 0 || [:len [/ip firewall mangle find where comment~"^uvpn-main: "]] > 0) do={ :error "Existing VPN firewall rules" }
:if ([:len [/ip firewall address-list find where list=$clients or list="uvpn-main-management" or comment~"^uvpn-main: "]] > 0 || [:len [/ip address find where comment=$tag]] > 0 || [:len [/routing table find where name~"^uvpn-rc-"]] > 0) do={ :error "Existing VPN lists, addresses or routing tables" }
:if ([:len [/ip route find where comment~"^uvpn-main: "]] > 0 || [:len [/routing rule find where comment~"^uvpn-main: "]] > 0 || [:len [/ip dhcp-server lease find where comment~"^uvpn-main: dhcp-pin"]] > 0) do={ :error "Existing VPN routes, routing rules or pinned DHCP leases" }
:local panelAddresses ""
:local clientNetworks [:toarray ""]
:foreach addressId in=[/ip address find where disabled=no and invalid=no] do={
    :local iface [/ip address get $addressId interface]
    :if ([:len [/interface list member find where list=$lan and interface=$iface and disabled=no]] > 0) do={
        :local cidr [:tostr [/ip address get $addressId address]]
        :local localIp [:pick $cidr 0 [:find $cidr "/"]]
        :set panelAddresses ($panelAddresses . $localIp . ",")
        :local network [/ip address get $addressId network]
        :local prefix [:pick $cidr ([:find $cidr "/"] + 1) [:len $cidr]]
        :set ($clientNetworks->($network . "/" . $prefix)) true
    }
}
:if ([:len $panelAddresses] = 0) do={ :error "No IPv4 address on an interface in the LAN list; panel forwarding cannot be configured" }
:set panelAddresses [:pick $panelAddresses 0 ([:len $panelAddresses] - 1)]
:if ([:len [/ip firewall nat find where chain=dstnat and protocol=tcp and dst-port=19091]] > 0 || [:len [/ip service find where disabled=no and port=19091]] > 0) do={ :error "TCP port 19091 is already in use" }
# Read independent upstream DNS before creating the container.
:local blockedDns ",0.0.0.0,172.31.41.1,172.31.41.2,"
:foreach id in=[/ip address find] do={
    :local address [:tostr [/ip address get $id address]]
    :set blockedDns ($blockedDns . [:pick $address 0 [:find $address "/"]] . ",")
}
:local safeDns do={
    :local ip [:toip $value]
    :if ([:typeof $ip] != "ip") do={ :return false }
    :if ([:pick [:tostr $ip] 0 4] = "127." || $ip in 198.18.0.0/16) do={ :return false }
    :if ([:typeof [:find $blocked ("," . [:tostr $ip] . ",")]] != "nil") do={ :return false }
    :return true
}
:local routerDnsPrimary ""
:foreach kind in={"servers";"dynamic-servers"} do={
    :foreach address in=[/ip dns get $kind] do={
        :local value [:tostr $address]
        :if ([$safeDns value=$value blocked=$blockedDns] = true) do={
            :if ([:typeof [:find ("," . $routerDnsPrimary . ",") ("," . $value . ",")]] = "nil") do={
                :if ([:len $routerDnsPrimary] > 0) do={ :set routerDnsPrimary ($routerDnsPrimary . ",") }
                :set routerDnsPrimary ($routerDnsPrimary . $value)
            }
        }
    }
}
:if ([:len $routerDnsPrimary] = 0) do={ :error "No independent upstream DNS in RouterOS; configure a DNS server outside this router and container" }
:local firstFilter [:pick [/ip firewall filter find where dynamic=no] 0]
:local firstNat [:pick [/ip firewall nat find where dynamic=no] 0]
:local restService [/ip service find where name="www-ssl" and dynamic=no]
:if ([:len $restService] != 1) do={ :error "RouterOS HTTPS service unavailable" }
:if ([/ip service get $restService disabled] = false || [/ip service get $restService port] != 443 || [/ip service get $restService certificate] != "none") do={
    :error "www-ssl is already configured; cannot provision an isolated REST endpoint"
}
:local serviceAddresses [/ip service get $restService available-from]
:if ([:len $serviceAddresses] > 0) do={ :error "www-ssl already has address restrictions; cannot provision REST" }
:if ([:len [/user find where name="uvpn-main-panel"]] > 0 || [:len [/user group find where name="uvpn-main-rest"]] > 0 || [:len [/certificate find where name="uvpn-main-ca" or name="uvpn-main-rest"]] > 0 || [:len [/routing table find where name="uvpn-main-direct"]] > 0 || [:len [/file find where name="uvpn-main-ca-export.crt"]] > 0) do={
    :error "Existing REST or WAN bypass resources; remove the previous version using its own uninstaller"
}
:if ([:len [/ip service find where disabled=no and port=8443]] > 0) do={ :error "REST port 8443 is already in use" }
# Identify only this release's data. Do not write to an older volume.
/file add name=$marker type=file
/file set [find where name=$marker] contents="uvpnc-0.76b"
:if ([/file get [find where name=$marker] contents] != "uvpnc-0.76b") do={ :error "Cannot write 0.76b installation marker" }
:onerror installError in={
    :foreach network,present in=$clientNetworks do={
        /ip firewall address-list add list=$clients address=$network comment=$tag
    }
    /interface veth add name=uvpn-main-veth comment=$tag address=172.31.41.2/24 gateway=172.31.41.1
    /interface bridge add name=uvpn-main-br protocol-mode=none comment=$tag
    /interface bridge port add bridge=uvpn-main-br interface=uvpn-main-veth
    /ip address add address=172.31.41.1/24 interface=uvpn-main-br comment=$tag
    /ip firewall filter add chain=forward dst-address=172.31.41.2 action=jump jump-target=uvpn-main-in comment=$tag
    :if ([:typeof $firstFilter] = "id") do={ /ip firewall filter move [find where comment=$tag and chain=forward] destination=$firstFilter }
    /ip firewall filter add chain=uvpn-main-in connection-state=established,related action=accept comment=$tag
    /ip firewall filter add chain=uvpn-main-in in-interface-list=$lan dst-address=172.31.41.2 protocol=tcp dst-port=9091 connection-state=new connection-nat-state=dstnat action=accept comment=$tag
    /ip firewall filter add chain=uvpn-main-in in-interface-list=$lan src-address-list=$clients protocol=tcp dst-port=9091 action=accept comment=$tag
    /ip firewall filter add chain=uvpn-main-in in-interface-list=$lan src-address-list=$clients protocol=udp dst-port=53 action=accept comment=$tag
    /ip firewall filter add chain=uvpn-main-in in-interface-list=$lan src-address-list=$clients protocol=tcp dst-port=53 action=accept comment=$tag
    /ip firewall filter add chain=uvpn-main-in action=drop comment=$tag
    :foreach localIp in=[:toarray $panelAddresses] do={
        /ip firewall nat add chain=dstnat in-interface-list=$lan dst-address=$localIp protocol=tcp dst-port=19091 action=dst-nat to-addresses=172.31.41.2 to-ports=9091 comment=$tag
    }
    /ip firewall nat add chain=srcnat src-address=172.31.41.2 out-interface-list=WAN ipsec-policy=out,none action=masquerade comment=$tag
    :if ([:typeof $firstNat] = "id") do={ /ip firewall nat move [find where comment=$tag] destination=$firstNat }
    /container mounts add list=uvpn-main src=("/" . $data) dst=/etc/mihomo
    :local restPassword [:rndstr length=48 from="abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"]
    /certificate add name=uvpn-main-ca common-name=UvpnC-Local-CA key-size=2048 days-valid=3650 key-usage=key-cert-sign,crl-sign
    /certificate sign uvpn-main-ca name=uvpn-main-ca
    # RouterOS publishes signed certificates after the sign command returns.
    :delay 5s
    /certificate add name=uvpn-main-rest common-name=172.31.41.1 subject-alt-name=IP:172.31.41.1 key-size=2048 days-valid=825 key-usage=digital-signature,key-encipherment,tls-server
    /certificate sign uvpn-main-rest ca=uvpn-main-ca name=uvpn-main-rest
    :delay 5s
    /certificate export-certificate uvpn-main-ca type=pem file-name=uvpn-main-ca-export
    :local caFile [/file find where name="uvpn-main-ca-export.crt"]
    :if ([:len $caFile] != 1) do={ :error "REST CA export failed" }
    :local caPem [/file get $caFile contents]
    :if ([:len $caPem] < 100) do={ :error "REST CA export is empty" }
    /file remove $caFile
    /user group add name=uvpn-main-rest policy=read,write,api,rest-api
    /user add name=uvpn-main-panel group=uvpn-main-rest address=172.31.41.2/32 password=$restPassword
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
    /container envs add list=uvpn-main key=MIHOMO_ROUTEROS_REST_PASSWORD value=$restPassword
    /container envs add list=uvpn-main key=MIHOMO_ROUTEROS_REST_CA value=$caPem
    :local firstInput [:pick [/ip firewall filter find where dynamic=no and chain=input] 0]
    :if ([:typeof $firstInput] = "id") do={
        /ip firewall filter add chain=input protocol=tcp dst-port=8443 action=drop comment=$tag place-before=$firstInput
    } else={
        /ip firewall filter add chain=input protocol=tcp dst-port=8443 action=drop comment=$tag
    }
    :local restDrop [:pick [/ip firewall filter find where chain=input and comment=$tag and action=drop] 0]
    /ip firewall filter add chain=input in-interface=uvpn-main-br src-address=172.31.41.2 dst-address=172.31.41.1 protocol=tcp dst-port=8443 action=accept comment=$tag place-before=$restDrop
    /ip firewall filter add chain=input in-interface=uvpn-main-br src-address=172.31.41.2 dst-address=172.31.41.1 protocol=udp dst-port=53 action=accept comment=$tag place-before=$restDrop
    /ip firewall filter add chain=input in-interface=uvpn-main-br src-address=172.31.41.2 dst-address=172.31.41.1 protocol=tcp dst-port=53 action=accept comment=$tag place-before=$restDrop
    /ip service set $restService disabled=no port=8443 certificate=uvpn-main-rest available-from=172.31.41.2/32
    /container add name=universal-vpn-core file=$image interface=uvpn-main-veth root-dir=$root mountlists=uvpn-main envlists=uvpn-main dns=$routerDnsPrimary memory-high=unlimited memory-max=unlimited logging=yes start-on-boot=no
} do={
    :if ([:len [/container find where name="universal-vpn-core"]] = 0) do={
        :foreach id in=[/ip service find where name="www-ssl" and dynamic=no and certificate="uvpn-main-rest"] do={
            /ip service set $id disabled=yes port=443 certificate=none available-from=""
        }
        :foreach id in=[/user find where name="uvpn-main-panel" and group="uvpn-main-rest"] do={ /user remove $id }
        :if ([:len [/user find where group="uvpn-main-rest"]] = 0) do={
            :foreach id in=[/user group find where name="uvpn-main-rest"] do={ /user group remove $id }
        }
        :foreach id in=[/certificate find where name="uvpn-main-rest" and common-name="172.31.41.1"] do={ /certificate remove $id }
        :foreach id in=[/certificate find where name="uvpn-main-ca" and common-name="UvpnC-Local-CA"] do={ /certificate remove $id }
        :foreach id in=[/file find where name="uvpn-main-ca-export.crt"] do={ /file remove $id }
        :local bypassTable [/routing table find where name="uvpn-main-direct"]
        :if ([:len $bypassTable] = 1) do={
            :foreach id in=[/ip route find where routing-table="uvpn-main-direct" and comment="uvpn-main: WAN bypass"] do={ /ip route remove $id }
            :if ([:len [/routing rule find where table="uvpn-main-direct"]] = 0 && [:len [/ip route find where routing-table="uvpn-main-direct"]] = 0) do={
                /routing table remove $bypassTable
            }
        }
        :foreach id in=[/container mounts find where list="uvpn-main"] do={ /container mounts remove $id }
        :foreach id in=[/container envs find where list="uvpn-main"] do={ /container envs remove $id }
        :foreach id in=[/ip firewall address-list find where list=$clients and comment=$tag] do={ /ip firewall address-list remove $id }
        :foreach id in=[/ip firewall nat find where comment=$tag] do={ /ip firewall nat remove $id }
        :foreach id in=[/ip firewall filter find where comment=$tag] do={ /ip firewall filter remove $id }
        :foreach id in=[/ip address find where comment=$tag] do={ /ip address remove $id }
        :foreach id in=[/interface bridge port find where bridge="uvpn-main-br" and interface="uvpn-main-veth"] do={ /interface bridge port remove $id }
        :foreach id in=[/interface bridge find where name="uvpn-main-br"] do={ /interface bridge remove $id }
        :foreach id in=[/interface veth find where name="uvpn-main-veth"] do={ /interface veth remove $id }
        :if ([:len [/file find where name=$root or name=$data]] = 0) do={
            :foreach id in=[/file find where name=$marker] do={ /file remove $id }
        }
    }
    :error ("installation failed: " . $installError)
}
:put ("Image: " . $image . ". Storage: " . $base . ". Waiting for container extraction...")
:local deadline ([/system resource get uptime] + 15m)
:local instance [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
:if ([:len $instance] != 1) do={ :error "Installed container entry not found" }
:while ([:len [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and stopped=yes]] != 1) do={
    :if ([:len [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]] != 1) do={
        :error "Container entry disappeared during extraction"
    }
    :if ([/system resource get uptime] >= $deadline) do={
        :error "Container did not reach S (stopped) within 15 minutes; check /container print detail and the container log"
    }
    :delay 2s
}
# Verify the extracted OCI configuration before allowing any start.
:if ([/container get $instance image-id] != $digest) do={
    :error "Wrong image. Do not start. Remove this installation and use the exact 0.76b ARMv7 or ARM64 TAR from this release."
}
:if ($upx && $base = $internal && [/system resource get free-hdd-space] < 16777216) do={
    :error "Less than 16 MiB free on internal storage. Container remains stopped. Use external storage."
}
/container set $instance start-on-boot=yes
:put "Image verified. Next: /container start [find where name=\"universal-vpn-core\" and interface=\"uvpn-main-veth\"]"
:foreach localIp in=[:toarray $panelAddresses] do={ :put ("Panel from LAN: http://" . $localIp . ":19091/") }
:put ("After starting the container: /import file-name=\"" . $base . "/02-enable-routing.rsc\"")
}
