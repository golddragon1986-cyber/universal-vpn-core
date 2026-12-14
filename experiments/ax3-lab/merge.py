"""Flatten snapshots from vpn_profile_runtime._config into the lab's main Mihomo.

The panel has already compiled routing, rule providers and FakeIP into main.
Both profile-connection and priority-profile-pool SOCKS listeners pin a
specific outbound. Replaying a second set of MATCH rules here would change
that contract. A provider pool is a snapshot, not an independent scheduler:
call merge again after a selection change, then reload the single core.
"""

from copy import deepcopy
from hashlib import sha256
import json
import re


_POOL = "PROFILE-POOL"
_LOCAL = {"127.0.0.1", "::1", "localhost"}
_BUILTINS = {"DIRECT", "REJECT", "REJECT-DROP", "PASS", "GLOBAL", "COMPATIBLE"}
_PRIVATE_DNS = re.compile(r"(?:tcp|udp)://127\.0\.0\.1:(?:10[234]|11[456])\d\d\b")


def scoped(profile_name: str, local_name: str) -> str:
    """Stable names even if the order of profile activation changes."""
    if local_name == _POOL:
        return profile_name
    prefix = sha256(profile_name.encode()).hexdigest()[:16]
    return f"LAB-{prefix}-{local_name}"


def _index(entries):
    result = {}
    if not isinstance(entries, list):
        raise ValueError("Expected a list of named entries")
    for item in entries:
        name = item.get("name") if isinstance(item, dict) else None
        if not isinstance(name, str) or not name or name in result or name in _BUILTINS:
            raise ValueError("Invalid, duplicated or reserved entry name")
        result[name] = item
    return result


def _expand_managed(main):
    """Promote enabled managed entries referenced by the panel's exact filters."""
    providers = main.get("proxy-providers", {})
    if "USER-MANAGED" not in providers and "managed" not in main:
        return
    if "managed" not in main:
        raise ValueError("Supply the local USER-MANAGED snapshot as main['managed']")
    managed = _index(main.pop("managed")["proxies"])
    promoted = {}
    for group in main["proxy-groups"]:
        sources = group.get("use", [])
        if "USER-MANAGED" not in sources:
            continue
        if (group.get("type") != "select" or group.get("proxies")
                or set(sources) - {"SRV", "USER-MANAGED"} or not group.get("filter")):
            raise ValueError("Expected an exact panel channel filter")
        name = re.sub(r"\\(.)", r"\1", group["filter"][1:-1])
        if not name or group["filter"] != "^" + re.escape(name) + "$":
            raise ValueError("Non-literal managed channel filter")
        if name not in managed:
            # The panel may also supply a channel backed only by SRV.
            if "SRV" not in sources or "SRV" not in providers:
                raise ValueError("Missing or unsupported managed channel")
            group["use"] = ["SRV"]
            continue
        del group["use"], group["filter"]
        group["proxies"] = [name]
        promoted[name] = managed[name]
    providers.pop("USER-MANAGED", None)
    main["proxies"].extend(promoted.values())


def _private_resolver(value):
    if isinstance(value, dict):
        return any(_private_resolver(v) for v in value.values())
    if isinstance(value, list):
        return any(_private_resolver(v) for v in value)
    return isinstance(value, str) and _PRIVATE_DNS.search(value)


def _scope_proxy(profile_name, proxy):
    name = proxy["name"]
    dialer = proxy.get("dialer-proxy")
    if dialer and dialer != "DIRECT":
        proxy["dialer-proxy"] = scoped(profile_name, dialer)
    proxy["name"] = scoped(profile_name, name)


def _spec(proxy):
    return json.dumps({k: v for k, v in proxy.items() if k != "name"}, sort_keys=True)


def _inline_pool(name, profile, pool, endpoints, providers):
    """Keep disabled probes disabled. Plain 'proxies' adds default URL tests."""
    sources = profile.get("proxy-providers", {})
    if (pool["use"] != ["profile-pool"] or pool.get("proxies") or pool.get("url")
            or set(sources) != {"profile-pool"} or sources["profile-pool"].get("type") != "file"
            or set(sources["profile-pool"]) - {"type", "path", "health-check"}
            or sources["profile-pool"].get("health-check", {}).get("enable")):
        raise ValueError("Unsupported profile pool source")
    selected = _index(deepcopy(profile.get("pool", {}).get("proxies", [])))
    provider = scoped(name, "profile-pool")
    if not selected or provider in providers:
        raise ValueError("Empty or conflicting pool snapshot")
    allowed = {_spec(outbound) for outbound in endpoints.values()}
    for label, item in selected.items():
        if label in endpoints and endpoints[label] != item:
            raise ValueError("Inconsistent selected proxy")
        # _pool can explicitly materialize DIRECT or REJECT on fallback.
        fallback = (re.fullmatch(r"PROFILE-PICK-[0-9a-f]{16}", label)
                    and set(item) == {"name", "type"} and item["type"] in ("reject", "direct"))
        if not fallback and _spec(item) not in allowed:
            raise ValueError("Unknown selected proxy")
        _scope_proxy(name, item)
    providers[provider] = {"type": "inline", "health-check": {"enable": False},
                           "payload": list(selected.values())}
    pool["use"] = [provider]
    pool["empty-fallback"] = "REJECT"


def _flatten(name, profile, providers):
    groups = _index(profile["proxy-groups"])
    if set(groups) != {_POOL} or profile.get("mode", "rule") != "rule":
        raise ValueError("Expected a single profile pool in rule mode")
    pool = groups[_POOL]
    if (pool["type"] not in {"load-balance", "fallback", "url-test", "select"}
            or pool.get("empty-fallback") not in (None, "REJECT")
            or any(pool.get(k) for k in ("include-all", "include-all-proxies", "include-all-providers",
                                         "filter", "exclude-filter", "exclude-type", "dialer-proxy"))):
        raise ValueError("Unsupported profile group")
    endpoints = _index(profile["proxies"])
    if not endpoints or _POOL in endpoints:
        raise ValueError("Missing or ambiguous profile endpoints")
    for start in endpoints:
        seen, cursor = set(), start
        while cursor and cursor != "DIRECT":
            if cursor in seen or cursor not in endpoints:
                raise ValueError("Invalid profile dialer chain")
            seen.add(cursor)
            cursor = endpoints[cursor].get("dialer-proxy")
    if pool.get("use"):
        _inline_pool(name, profile, pool, endpoints, providers)
    else:
        if profile.get("proxy-providers") or "pool" in profile:
            raise ValueError("Unexpected provider for native group")
        members = pool.get("proxies")
        if not members or not isinstance(members, list) or set(members) - endpoints.keys():
            raise ValueError("Missing or empty profile pool")
        pool["proxies"] = [scoped(name, member) for member in members]
    pool["name"] = name
    for outbound in endpoints.values():
        _scope_proxy(name, outbound)
    return endpoints, pool


def _loopback(proxy):
    return proxy.get("type") == "socks5" and proxy.get("server") in _LOCAL


def _merge(main, profiles):
    main.setdefault("proxies", [])
    main.setdefault("proxy-groups", [])
    if main.get("mode", "rule") != "rule":
        raise ValueError("The main config must run in rule mode")
    if _private_resolver(main.get("dns")):
        raise ValueError("A private profile DNS listener requires a standalone main DNS policy")
    if any(group.get(flag) for group in main["proxy-groups"]
           for flag in ("include-all", "include-all-proxies", "include-all-providers")):
        raise ValueError("Wildcard group could capture a private profile endpoint")
    _expand_managed(main)
    proxies = _index(main["proxies"])
    _index(main["proxies"] + main["proxy-groups"])
    ports = {}
    for name, profile in profiles.items():
        endpoints, pool = _flatten(name, profile, main.setdefault("proxy-providers", {}))
        main["proxy-groups"].append(pool)
        main["proxies"].extend(endpoints.values())
        listeners = _index(profile["listeners"])
        for listener in listeners.values():
            target, port = listener["proxy"], listener["port"]
            if (listener["type"] != "socks" or listener["listen"] not in _LOCAL
                    or target not in {*endpoints, _POOL} or type(port) is not int
                    or not 1 <= port <= 65535 or port in ports):
                raise ValueError("Unsupported or ambiguous profile listener")
            ports[port] = scoped(name, target)
        primary = listeners["profile-connection"]
        if (name not in proxies or not _loopback(proxies[name])
                or proxies[name]["port"] != primary["port"] or primary["proxy"] != _POOL):
            raise ValueError("Profile does not match the main SOCKS outbound")

    retained = []
    for proxy in main["proxies"]:
        if _loopback(proxy) and proxy.get("port") in ports:
            alias = proxy["name"]
            if (alias not in proxies or proxy.get("udp") is False
                    or set(proxy) - {"name", "type", "server", "port", "udp"}):
                raise ValueError("Unsupported SOCKS link to a removed listener")
            if alias not in profiles:
                main["proxy-groups"].append({"name": alias, "type": "select", "proxies": [ports[proxy["port"]]]})
        else:
            if _loopback(proxy) and proxy["name"].startswith("PROFILE-PRIORITY-"):
                raise ValueError("Unresolved profile priority")
            retained.append(proxy)
    main["proxies"] = retained
    _index(retained + main["proxy-groups"])
    if _index(main["proxy-groups"]).keys() & main["proxy-providers"].keys():
        raise ValueError("Group name collides with a provider")
    return main


def merge(main: dict, profiles: dict[str, dict]) -> dict:
    """Return a new config. No file I/O, subprocesses or mutations of inputs.

    Keys are main outbound names, e.g. 'profile-a' without the CHANNEL-
    prefix. Values are internal Mihomo configs plus 'pool' containing the
    decoded pool.json for managed selections. For file-backed main channels,
    supply the decoded user-proxies.yaml in main['managed'].
    """
    if not isinstance(profiles, dict) or not isinstance(main, dict):
        raise ValueError("Expected config objects")
    if not profiles:
        return deepcopy(main)
    try:
        return _merge(deepcopy(main), {name: deepcopy(profile) for name, profile in profiles.items()})
    except (KeyError, TypeError, AttributeError) as error:
        raise ValueError("Malformed profile or main configuration") from error
