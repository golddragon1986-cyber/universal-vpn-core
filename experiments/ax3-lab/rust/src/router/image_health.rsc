:local uxHealth do={
    :local hits 0
    :for tick from=1 to=50 do={
        :delay 2s
        :local good false
        :if ([/container get $item running]=true && [/container get $item image-id]=$digest) do={
            :do {
                :local reply [/tool fetch url=$url output=user as-value idle-timeout=3s]
                :local info [:deserialize ($reply->"data") from=json options=json.no-string-conversion]
                :if (($info->"ready")=true && ($info->"trial")=false && ($info->"version")=$version) do={:set good true}
            } on-error={}
        }
        :if ($good) do={:set hits ($hits + 1)} else={:set hits 0}
        :if ($hits=3 && [/container get $item running]=true && [/container get $item image-id]=$digest) do={:return true}
    }
    :return false
}
