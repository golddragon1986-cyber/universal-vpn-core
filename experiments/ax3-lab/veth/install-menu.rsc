# Both prompts run before the first download or write. Numbers refer only to
# this menu. An unattended installation must use stable mount names.
:local askNumber do={
    :local reply ""
    :while (true) do={
        :onerror inputError in={
            :set reply [:tostr [:terminal/ask $1]]
        } do={ :error "No interactive terminal. Set uvpn083Package and uvpn083Disk before import." }
        :if ([:len $reply] = 0 || $reply = "0") do={ :error "Installation cancelled" }
        :local number [:tonum $reply]
        :if ([:typeof $number] = "num" && [:tostr $number] = $reply && $number >= 1 && $number <= $2) do={ :return $number }
        :put ("Choose a number from 1 to " . $2 . ", or 0 to cancel.")
    }
}
:local required $fullBytes
:local diskOrder {"internal"}
:foreach key,diskId in=$diskIds do={ :set diskOrder ($diskOrder,$key) }
:local promptImage ([:len $variant] = 0)
# The disk plan includes 15 MiB for subscription data and logs. Peak RAM is
# the measured increase on clean 0.81b boots. Neither value gates installation.
:local fullPlan 100
:local upxPlan 50
:local fullPeak "38.7"
:local upxPeak "81.8"
:if ($arch = "arm64") do={
    :set fullPeak "48.9"
    :set upxPeak "97.1"
}
:local target ""
:while ([:len $target] = 0) do={
    :if ($promptImage) do={
        :put ("Universal VPN Core " . $tag . " | " . $model)
        :put "Disk plan includes 15 MiB for subscriptions and logs."
        :put "RAM peaks measured during a clean 0.81b install and first start."
        :put ("1. Full (uncompressed) - plan " . $fullPlan . " MiB disk | RAM peak " . $fullPeak . " MiB")
        :put ("   Installer minimum: " . ($fullBytes / 1048576) . " MiB free disk")
        :put ("2. UPX (compressed) - plan " . $upxPlan . " MiB disk | RAM peak " . $upxPeak . " MiB")
        :put ("   Installer minimum: " . ($upxBytes / 1048576) . " MiB free disk, " . ($downloadRam / 1048576) . " MiB free RAM")
        :local pickImage [$askNumber "Image [1-2, 0 or Enter cancels]: " 2]
        :set variant "plain"
        :if ($pickImage = 2) do={ :set variant "upx" }
    }
    :set required $fullBytes
    :if ($variant = "upx") do={ :set required $upxBytes }
    :local choices [:toarray ""]
    :local canTryOther false
    :local ramOK ([/system resource get free-memory] >= $downloadRam)
    :foreach key in=$diskOrder do={
        :local freeBytes ($freeByName->$key)
        :if ([:typeof $freeBytes] = "num" && ([:len $diskChoice] = 0 || $key = $diskChoice)) do={
            :if ($freeBytes >= $fullBytes || ($ramOK && $freeBytes >= $upxBytes)) do={ :set canTryOther true }
            :if ($freeBytes >= $required && ($variant = "plain" || $ramOK)) do={ :set choices ($choices,$key) }
        }
    }
    :if ([:len $diskChoice] = 0 && [:len $choices] > 0) do={
        :put ("Installation disk - " . ($required / 1048576) . " MiB free required")
        :local index 0
        :foreach key in=$choices do={
            :set index ($index + 1)
            :local title $key
            :if ($key = "internal") do={ :set title "Internal" }
            :local freeMiB (($freeByName->$key) / 1048576)
            :local warning ""
            :if ($variant = "upx" && $freeMiB < $upxPlan) do={ :set warning (" (below " . $upxPlan . " MiB plan)") }
            :put ($index . ". " . $title . " - " . $freeMiB . " MiB free" . $warning)
        }
        :local pickDisk [$askNumber "Disk number [0 or Enter cancels]: " $index]
        :set diskChoice [:pick $choices ($pickDisk - 1)]
    }
    :if ([:len $choices] > 0) do={
        :set target ($diskChoice . "/universal-vpn")
        :if ($diskChoice = "internal") do={ :set target $internal }
    } else={
        :if ($variant = "upx" && !$ramOK) do={
            :put ("UPX needs " . ($downloadRam / 1048576) . " MiB of free RAM before download")
        } else={
            :put ("No suitable target for " . $variant . ". Need " . ($required / 1048576) . " MiB on internal storage or a writable ext4 disk.")
        }
        :if (!$promptImage || !$canTryOther) do={ :error "Check the selected disk, free space and RAM." }
        :put "Choose a different image."
    }
}
:local upx ($variant = "upx")
:local image $plain
:if ($upx) do={
    :set image $packed
    :if ([:len [/disk find where slot=$ramSlot or mount-point=$ramSlot]] > 0 || [:len [/file find where name=$ramSlot]] > 0) do={ :error "uvpn083ram already exists. Check its owner before retrying." }
    :if ([:len [/container find where extracting=yes]] > 0) do={ :error "Another container is extracting" }
} else={
    :if ([:len [/file find where name=($ramSlot . "/" . $packed)]] > 0) do={ :error "A staged UPX TAR already exists. Check uvpn083ram first." }
}
# A drive may have been unplugged during a prompt or a download.
:local checkTarget do={
    :if ([:len [/file find where name=$4]] > 0) do={ :error ("Target already exists: " . $4) }
    :if ($1 = "internal") do={
        :if ([/system resource get free-hdd-space] < $3) do={ :error "Insufficient internal storage" }
    } else={
        :local found [/disk find where mount-point=$1 and mounted=yes and mount-filesystem=yes]
        :if ([:len $found] != 1 || [:pick $found 0] != $2) do={ :error "Selected disk changed or unmounted" }
        :if ([/disk get $2 fs] != "ext4" || [/disk get $2 mount-read-only] != false || [/disk get $2 type] = "tmpfs" || [:typeof [/disk get $2 free]] != "num" || [/disk get $2 free] < $3) do={ :error "Selected disk is no longer suitable" }
    }
}
$checkTarget $diskChoice ($diskIds->$diskChoice) $required $target
