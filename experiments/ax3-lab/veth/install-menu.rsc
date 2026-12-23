# Both prompts run before the first download or write. Numbers refer only to
# this menu. An unattended installation must use stable mount names.
:local askNumber do={
    :local reply ""
    :while (true) do={
        :onerror inputError in={
            :set reply [:terminal/ask $1]
        } do={ :error "No interactive terminal. Set uvpn083Package and uvpn083Disk before import." }
        # Enter returns an empty string. A missing terminal returns nil.
        :if ([:typeof $reply] != "str") do={ :error "No interactive terminal. Set uvpn083Package and uvpn083Disk before import." }
        :if ($reply = "0") do={ :error "Installation cancelled" }
        :if ([:len $reply] = 0) do={ :return $3 }
        :local number [:tonum $reply]
        :if ([:typeof $number] = "num" && [:tostr $number] = $reply && $number >= 1 && $number <= $2) do={ :return $number }
        :put ("Choose a number from 1 to " . $2 . ", or 0 to cancel.")
    }
}
:local required $fullBytes
:local diskOrder {"internal"}
:foreach key,diskId in=$diskIds do={ :set diskOrder ($diskOrder,$key) }
:local promptImage ([:len $variant] = 0)
:local downloadRam $fullRam
:local fullPeak ($ramPeaks->$plain)
:local upxPeak ($ramPeaks->$packed)
:local target ""
:while ([:len $target] = 0) do={
    # Derive defaults from the same eligible disks presented in the next menu.
    :local freeRam [/system resource get free-memory]
    :local fullDisks [:toarray ""]
    :local upxDisks [:toarray ""]
    :foreach key in=$diskOrder do={
        :local freeBytes ($freeByName->$key)
        :if ([:typeof $freeBytes] = "num" && ([:len $diskChoice] = 0 || $key = $diskChoice)) do={
            :if ($freeRam >= $fullRam && $freeBytes >= $fullBytes) do={ :set fullDisks ($fullDisks,$key) }
            :if ($freeRam >= $upxRam && $freeBytes >= $upxBytes) do={ :set upxDisks ($upxDisks,$key) }
        }
    }
    :if ($promptImage) do={
        :put ("Universal VPN Core " . $tag . " | " . $model)
        :put "Disk minimum includes 15 MiB for subscriptions and logs."
        :put "Free RAM = 0.81b peak + 20%, rounded up to 4 MiB steps."
        :put "In those tests Full staged the TAR on disk, UPX in RAM."
        :put ("1. Full (uncompressed) - " . ($fullBytes / 1048576) . " MiB disk, " . ($fullRam / 1048576) . " MiB free RAM")
        :put ("   Previous RAM peak: " . $fullPeak . " MiB")
        :put ("2. UPX (compressed) - " . ($upxBytes / 1048576) . " MiB disk, " . ($upxRam / 1048576) . " MiB free RAM")
        :put ("   Previous RAM peak: " . $upxPeak . " MiB")
        :if ([:len $fullDisks] = 0 && [:len $upxDisks] = 0) do={ :error "No image fits. Check free disk space and RAM." }
        :local firstImage 1
        :if ([:len $fullDisks] = 0) do={ :set firstImage 2 }
        :local pickImage [$askNumber ("Image [1-2, Enter=" . $firstImage . ", 0 cancels]: ") 2 $firstImage]
        :set variant "plain"
        :if ($pickImage = 2) do={ :set variant "upx" }
    }
    :set required $fullBytes
    :set downloadRam $fullRam
    :local choices $fullDisks
    :if ($variant = "upx") do={
        :set required $upxBytes
        :set downloadRam $upxRam
        :set choices $upxDisks
    }
    :if ([:len $diskChoice] = 0 && [:len $choices] > 0) do={
        :put ("Installation disk - " . ($required / 1048576) . " MiB free required")
        :local index 0
        :foreach key in=$choices do={
            :set index ($index + 1)
            :local title $key
            :if ($key = "internal") do={ :set title "Internal" }
            :local freeMiB (($freeByName->$key) / 1048576)
            :put ($index . ". " . $title . " - " . $freeMiB . " MiB free")
        }
        :local pickDisk [$askNumber "Disk number [Enter=1, 0 cancels]: " $index 1]
        :set diskChoice [:pick $choices ($pickDisk - 1)]
    }
    :if ([:len $choices] > 0) do={
        :set target ($diskChoice . "/universal-vpn")
        :if ($diskChoice = "internal") do={ :set target $internal }
    } else={
        :if ($freeRam < $downloadRam) do={
            :put ($variant . " needs " . ($downloadRam / 1048576) . " MiB of free RAM before download")
        } else={
            :put ("No suitable target for " . $variant . ". Need " . ($required / 1048576) . " MiB on internal storage or a writable ext4 disk.")
        }
        :if (!$promptImage) do={ :error "Check the selected disk, free space and RAM." }
        :put "Choose a different image."
    }
}
:local image $plain
:if ($variant = "upx") do={ :set image $packed }
:if ([:len [/disk find where slot=$ramSlot or mount-point=$ramSlot]] > 0 || [:len [/file find where name=$ramSlot]] > 0) do={ :error "uvpn083ram already exists. Check its owner before retrying." }
:if ([:len [/container find where extracting=yes]] > 0) do={ :error "Another container is extracting" }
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
