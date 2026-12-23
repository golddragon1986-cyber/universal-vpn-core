# Only a disabled, unassigned HTTPS service may be used. Its address list
# is preserved by 01 and restored by the matching 04.
:local checkRest do={
    :local svc [/ip service find where name="www-ssl" and dynamic=no]
    :if ([:len $svc] != 1) do={ :error "RouterOS HTTPS service unavailable" }
    :if ([/ip service get $svc disabled] != true || [/ip service get $svc port] != 443 || [/ip service get $svc certificate] != "none") do={
        :error "www-ssl is already configured; cannot provision an isolated REST endpoint"
    }
    :if ([:len [/ip service find where disabled=no and port=8443]] > 0) do={ :error "REST port 8443 is already in use" }
    :local prior [/ip service get $svc available-from]
    :if ([:len $prior] > 0) do={
        :local encoded [:serialize value=$prior to=json options=json.no-string-conversion]
        :if ([:typeof $prior] != "array" || [:len $encoded] >= 60000) do={ :error "Cannot save www-ssl address restrictions" }
        :local decoded [:deserialize value=$encoded from=json options=json.no-string-conversion]
        :if ([:tostr $decoded] != [:tostr $prior]) do={ :error "Cannot restore www-ssl address restrictions" }
    }
    :return [:pick $svc 0]
}
:local restService [$checkRest]
