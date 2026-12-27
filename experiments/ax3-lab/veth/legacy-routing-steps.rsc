    :foreach key in=$files do={
        :local destination ($target . "/" . $key)
        :local fileBytes ($sizes->$key)
        :do {
            /tool fetch url=($api . "/assets/" . ($ids->$key)) http-header-field="Accept: application/octet-stream" dst-path=$destination check-certificate=yes
        } on-error={ :error ("Download failed: " . $key . ". Inspect the incomplete folder " . $target) }
        :local fileId [/file find where name=$destination]
        :if ([:len $fileId] != 1 || [/file get $fileId size] != $fileBytes) do={ :error ("Invalid download: " . $key) }
    }
