# Older RouterOS needs an explicit registry URL even on a clean router.
:local hubCheck do={
    :local registry [:tostr [/container config get registry-url]]
    :if ([:len $registry] > 0 && $registry != "https://registry-1.docker.io" && $registry != "https://registry-1.docker.io/") do={
        :error "A different registry is configured. Keep it and use the GitHub installer, or select Docker Hub first."
    }
    :if ([:len $registry] = 0 && ([:len [/container config get username]] > 0 || [:len [/container config get password]] > 0)) do={ :error "Empty registry URL with saved credentials. Check /container config first." }
    :if ([:len [/container find where extracting=yes]] > 0) do={ :error "Another container is extracting" }
    :foreach job in=[/container find] do={
        :if ([/container get $job "downloading/extracting"] = true) do={ :error "Another image download is active" }
    }
    :if ([:len [/disk find where slot="uvpn093hub" or mount-point="uvpn093hub"]] > 0 || [:len [/file find where name="uvpn093hub"]] > 0) do={ :error "uvpn093hub already exists. Do not remove an unrelated disk." }
}
$hubCheck
