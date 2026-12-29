# Only the old service's exact lower layers, never the directory itself.
:if ([:tostr [/container config get layer-dir]]!=$privateLayers) do={
    :foreach key in=$previousLayers do={
        :if ([:len $key]=64 && $key~"^[a-f0-9]+\$") do={
            :local path ($base . "/layers/" . $key)
            :local safe true
            :foreach c in=[/container find] do={
                :if ([/container get $c "downloading/extracting"]=true || [:tostr [/container get $c layer-dir]]=$privateLayers) do={:set safe false}
            }
            :foreach m in=[/container mounts find] do={
                :local src [:tostr [/container mounts get $m src]]
                :if ($src=$privateLayers || [:pick $src 0 ([:len $privateLayers]+1)]=($privateLayers . "/")) do={:set safe false}
            }
            :local orphan [/file find where name=$path and type="container store"]
            :if ($safe && [:len $orphan]=1 && [:len [/container layers find where name=$key and layer-dir=$privateLayers]]=0) do={/file remove $orphan}
        }
    }
}
