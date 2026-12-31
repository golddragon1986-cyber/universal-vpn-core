# This is a global RouterOS setting. Only an administrator who can actually
# see two empty credential fields may seed it, after successful installation.
:do {
    :if ([:len [:tostr [/container config get registry-url]]]=0) do={
        :local uvRegEmpty do={
            :local field [/container config get $1]
            :return ([:typeof $field]="str" && [:len $field]=0)
        }
        :if ([$uvRegEmpty "username"] && [$uvRegEmpty "password"]) do={
            :if ([:len [:tostr [/container config get registry-url]]]=0) do={
                /container config set registry-url="https://registry-1.docker.io"
                :log info "UvpnC configured Docker Hub for image updates"
            }
        } else={
            :log warning "UvpnC left registry-url empty. Registry credentials are present or hidden"
        }
    }
} on-error={ :log warning "UvpnC could not set the default registry. Check /container config" }
