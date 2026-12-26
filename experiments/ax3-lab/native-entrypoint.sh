#!/bin/sh
set -eu
umask 077
export MIHOMO_REALITY_COMPAT=1

if [ "${UVPNC_COPY_083:-}" = 1 ]; then
    exec /usr/local/bin/uvpnc-lab native-copy-083
fi

# In case of power loss while trying a panel, the last verified supervisor
# recovers the transaction before it starts a new process.
root=/usr/local/lib/uvpnc-updates
if [ -f "$root/transaction" ] && [ -x "$root/panel.rescue" ]; then
    exec "$root/panel.rescue" native-supervise
fi
exec /usr/local/bin/uvpnc-lab native-supervise
