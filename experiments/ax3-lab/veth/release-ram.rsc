:local releaseRam do={
    :if ([:typeof $owned] != "id") do={ :return false }
    :local found [/disk find where slot=$slotName and type="tmpfs"]
    :if ([:len $found] = 0) do={ :return false }
    :if ([:len $found] != 1 || [:pick $found 0] != $owned) do={ :error "RAM disk identity changed; not removing it" }
    :if ([/disk get $owned mount-point] != $slotName) do={ :error "RAM disk mount changed; not removing it" }
    :if ([:len [/container find where extracting=yes]] > 0) do={
        :put "Extraction still in progress. Retained uvpn083ram."
        :return false
    }
    :foreach item in=[/file find where name~"^uvpn083ram/"] do={
        :if ([/file get $item name] != ($slotName . "/" . $tarName)) do={ :error "Unexpected files. Retained uvpn083ram." }
    }
    /disk remove $owned
    :return true
}
