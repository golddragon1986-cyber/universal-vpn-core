"""Two independent profile routes. No external servers, secrets or subscriptions."""

from copy import deepcopy
from merge import merge

LOOPBACK = "127.0.0.1"
BASE = {"allow-lan": False, "bind-address": LOOPBACK, "mode": "rule", "log-level": "error",
        "profile": {"store-selected": False, "store-fake-ip": False},
        "geo-auto-update": False, "ipv6": False, "find-process-mode": "off"}


def inputs(count=2):
    if count not in (1, 2):
        raise ValueError("the lab uses one or two profiles")
    main = {**BASE, "external-controller": LOOPBACK + ":9090", "mixed-port": 1080,
            "proxies": [], "proxy-groups": [], "rules": []}
    profiles = {}
    for i, label in enumerate("ab"[:count]):
        name, port, channel = "profile-" + label, 18600 + i, "CHANNEL-" + label.upper()
        main["proxies"].append({"name": name, "type": "socks5", "server": LOOPBACK,
                                "port": port, "udp": True})
        main["proxy-groups"].append({"type": "select", "name": channel, "proxies": [name]})
        main["rules"].append(f"DOMAIN,{label}.invalid,{channel}")
        # Identical local names across profiles exercise namespace isolation.
        servers = [{"type": "http", "name": f"proxy-{n}", "server": LOOPBACK,
                    "port": 21000 + 10*i + n} for n in (1, 2)]
        profiles[name] = {
            **BASE, "proxies": servers,
            "proxy-providers": {"profile-pool": {"type": "file", "path": "./pool.json",
                                                  "health-check": {"enable": False}}},
            "proxy-groups": [{"name": "PROFILE-POOL", "type": "load-balance",
                              "strategy": "round-robin", "use": ["profile-pool"]}],
            "listeners": [{"name": "profile-connection", "type": "socks", "listen": LOOPBACK,
                           "port": port, "udp": True, "proxy": "PROFILE-POOL"}],
            "rules": ["MATCH,PROFILE-POOL"],
            "pool": {"proxies": [dict(server, name=f"PROFILE-PICK-{index}")
                                 for index, server in enumerate(servers)]},
        }
    main["rules"].append("MATCH,REJECT")
    return deepcopy(main), deepcopy(profiles)


def fixtures():
    configs = {}
    for count in (1, 2):
        main, profiles = inputs(count)
        configs[f"split-{count}"] = deepcopy(main)
        configs[f"single-{count}"] = merge(main, profiles)
        if count == 2:
            for name, cfg in deepcopy(profiles).items():
                configs[name + "/pool"] = cfg.pop("pool")
                configs[name + "/config"] = cfg
            # Only A loses a member. B must keep its independent round robin.
            profiles["profile-a"]["pool"]["proxies"].pop(0)
            configs["reduced"] = merge(main, profiles)
            main["rules"][0] = "DOMAIN,a.invalid,CHANNEL-B"
            configs["switched"] = merge(main, profiles)
    return configs
