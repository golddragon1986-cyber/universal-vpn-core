"""Prepare split and single-core T2 test fixtures entirely in memory."""

from copy import deepcopy
from ipaddress import ip_address

from merge import merge

HOST = "speedtest.wtnet.de"
SOURCE = "10.0.0.35/32"


def prepare(cfg, selected):
    """Keep the original lab restrictions without reading or staging router files."""
    if len(selected["proxies"]) != 2 or not all(p["type"] == "vless" for p in selected["proxies"]):
        raise ValueError("Expected the two active VLESS test servers")
    for server in selected["proxies"]:
        address = ip_address(server["server"])
        if not address.is_global or address.is_multicast or "dialer-proxy" in server:
            raise ValueError("Expected a public IP with no chained dialer")
    base = {"mode": "rule", "log-level": "silent", "geo-auto-update": False, "ipv6": False,
            "profile": {"store-selected": False, "store-fake-ip": False}, "find-process-mode": "off"}
    profile = {**base, "proxies": cfg["proxies"], "proxy-groups": cfg["proxy-groups"],
               "proxy-providers": cfg["proxy-providers"], "pool": selected,
               "listeners": [{"name": "profile-connection", "type": "socks", "listen": "127.0.0.1",
                              "port": 18600, "proxy": "PROFILE-POOL", "udp": True}],
               "rules": ["MATCH,PROFILE-POOL"]}
    main = {**base, "mixed-port": 1080, "external-controller": "127.0.0.1:9090",
            "allow-lan": True, "bind-address": "*", "lan-allowed-ips": [SOURCE, "127.0.0.1/32"],
            "proxies": [{"name": "lab-t2", "type": "socks5", "server": "127.0.0.1",
                         "port": 18600, "udp": True}],
            "proxy-groups": [{"type": "select", "name": "CHANNEL-t2", "proxies": ["lab-t2"]}],
            "rules": [f"AND,((SRC-IP-CIDR,{SOURCE}),(DOMAIN,{HOST})),CHANNEL-t2", "MATCH,REJECT"]}
    flattened = merge(main, {"lab-t2": profile})
    del profile["pool"]
    return {"profile/config": deepcopy(profile), "profile/pool": deepcopy(selected),
            "split/config": main, "single/config": flattened}
