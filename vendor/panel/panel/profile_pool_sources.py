"""Resolve scheduler pool references against one snapshot of managed VPN connections."""

from hashlib import sha256
from ipaddress import ip_address
import json
from urllib.parse import urlsplit

import balancer_conditions
import profile_pool_settings as settings
import proxy_manager
from vpn_import import TYPES


_CHANGED = "Группа серверов изменилась. Обновите страницу."


def _key(kind, profile, name):
    # The identifier stays stable when the feed replaces the transport or credentials.
    raw = json.dumps([profile, name], ensure_ascii=False).encode()
    return kind + "-" + sha256(raw).hexdigest()[:24]


def group_key(profile_id, group):
    return _key("g", profile_id, group)


def server_key(profile_id, tag):
    return _key("s", profile_id, tag)


def policy_for_group(db, key):
    """Find a provider's probe policy without rebuilding the endpoint index."""
    from vpn_balancers import _profile_rows

    for route, node, _ in _profile_rows(db):
        base = node["provider_profile"]
        for group in (base["policy"]["balancer_tag"], *base.get("pool_groups", {})):
            if group_key("pool-" + route, group) == key:
                return settings.selected_model(base, {"group": group})["policy"]
    return None


def defaults():
    return {
        "balancer_tag": "custom", "candidate_tags": [], "observe_tags": [], "fallback_tag": "",
        "expected": 1, "max_rtt_ms": 0, "baselines_ms": [], "cost_by_tag": {}, "tolerance": 0,
        "probe": {"url": proxy_manager.TEST, "mode": "simple", "connectivity": "", "sampling": 1,
                  "interval_seconds": balancer_conditions.INTERVAL, "http_method": "GET",
                  "timeout_seconds": balancer_conditions.TIMEOUT / 1000},
    }


def _compatible(proxy):
    # A standalone Mihomo process has no access to the parent proxy graph.
    if (not isinstance(proxy, dict) or proxy.get("type") not in TYPES or not proxy.get("name")
            or proxy.get("dialer-proxy") or proxy.get("xray_outbound")):
        return False
    host = str(proxy.get("server", "")).strip().rstrip(".").strip("[]").lower()
    if host == "localhost" or host.endswith(".localhost"):
        return False
    try:
        addr = ip_address(host)
    except ValueError:
        return True
    addr = getattr(addr, "ipv4_mapped", None) or addr
    return not (addr.is_loopback or addr.is_unspecified)


def _identity(proxy):
    from vpn_subscriptions import identity

    try:
        return identity(proxy)
    except (KeyError, TypeError, ValueError):
        # Older unmanaged records may not have a conventional host and port.
        return None


def _index(db, owner):
    from vpn_balancers import profile_groups, shared_members

    nodes = {node["proxy"]["name"]: node for node in db.get("nodes", ())
             if not node.get("stale") and not node.get("replacement_for")}
    home = nodes.get(owner.removeprefix("pool-"), {}).get("provider_profile", {})
    reserved = set(home.get("proxies", ()))
    groups, servers, proxies, channels = [], {}, {}, {}
    ordinary = {name: node for name, node in nodes.items() if not node.get("provider_profile_key")
                and not node.get("provider_profile") and node.get("client", "mihomo") == "mihomo"
                and _compatible(node["proxy"])}
    physical = {}
    for name, node in ordinary.items():
        if not node.get("subscription") or node.get("connection_provider") or node.get("tls_fingerprint"):
            continue
        if identity := node.get("source_key") or _identity(node["proxy"]):
            physical[node["subscription"], identity] = name
    aliases, singles, copies = {}, {}, {}

    def add(profile, raw, proxy, name, subscription):
        key = server_key(profile, raw)
        tag = raw
        if not owner or profile != owner:
            tag = key
            while tag in reserved:
                tag = "_" + tag
        servers[key] = {"key": key, "tag": tag, "name": name, "subscription": subscription,
                        "profile": profile, "raw": raw}
        proxies[tag] = proxy
        return tag

    # Expand only original outbounds, never a profile's local SOCKS listener or
    # another task's selected sources. Even LOADBALANCE can contain its owner.
    for sid, route, info in proxy_manager.subscription_profiles(db, nodes):
        node = nodes[route]
        base = node.get("provider_profile")
        if not base:
            continue
        profile = "pool-" + route
        label, _ = proxy_manager.connection_label(route, node, subscription=True, profile=info)
        subscription = db["subscriptions"][sid].get("name") or sid
        override = node.get("provider_pool_settings")
        if node.get("provider_balance_strategy", "provider") != "provider":
            override = None
        policy = settings.selected_model(base, override)["policy"]
        tags = {}
        single = len(base["proxies"]) == 1 and not policy.get("balancer_tag")
        for raw, proxy in base["proxies"].items():
            if not _compatible(proxy):
                continue
            # Older feeds store the keys as a list, without their tag mapping.
            # The mapping cannot be inferred by position when selectors overlap.
            source = node.get("provider_profile_tag_keys", {}).get(raw)
            if physical and not source:
                source = _identity(proxy)
            match = physical.get((sid, source))
            if match and {**ordinary[match]["proxy"], "name": proxy["name"]} != proxy:
                # The import identity deliberately ignores some compatibility
                # options. Only an exact copy can stand in for the profile.
                match = None
            if single and match:
                singles[route] = match
                continue
            tag = add(profile, raw, proxy, label if single else f"{label} · {raw}", subscription)
            tags[raw] = tag
            if match:
                aliases.setdefault(match, tag)
                copies[tag] = match
        channels[route] = [tags[t] for t in policy["candidate_tags"] if t in tags]

    for item in profile_groups(db):
        profile, values = item["id"], item["defaults"]
        mapped = {raw: servers[key]["tag"] for raw in item["members"]
                  if (key := server_key(profile, raw)) in servers}
        if not mapped:
            continue
        if profile != owner:
            values["fallback"] = mapped.get(values["fallback"], "")
        values["costs"] = {mapped[k]: v for k, v in values["costs"].items() if k in mapped}
        groups.append({**item, "key": group_key(profile, item["group"]), "members": list(mapped.values())})

    for name, node in ordinary.items():
        proxy = node["proxy"]
        sid = node.get("subscription", "")
        subscription = db.get("subscriptions", {}).get(sid, {}).get("name") or sid
        channels[name] = [aliases.get(name) or add("", name, proxy, node.get("source_label") or name, subscription)]
    for route, name in singles.items():
        channels[route] = channels[name]

    generic = defaults()
    host = urlsplit(generic["probe"]["url"]).hostname

    def system_group(key, name, routes):
        members = list(dict.fromkeys(tag for route in routes for tag in channels.get(route, ())))
        if members:
            groups.append({"key": group_key("", key), "id": "", "group": key, "name": name, "subscription": "",
                           "host": host, "defaults": settings.values(generic), "members": members})

    system_group("LOADBALANCE", "LOADBALANCE", shared_members(db, channels))
    for key, row in db.get("balancers", {}).items():
        members, pools = balancer_conditions.pool_members(db, key, row, channels={n: "node:" + n for n in channels})
        routes = (entry.removeprefix("node:") for member in members for entry in pools.get(member, (member,)))
        system_group(key, row["name"], routes)
    data = {"groups": groups, "servers": list(servers.values()), "defaults": settings.values(generic)}
    return data, proxies, copies


def catalog(db, owner=""):
    """Return labels and typed form defaults, with no endpoint configuration."""
    return _index(db, owner)[0]


def resolve(db, owner, sources):
    """Expand a selection in order, probing an overlapping server only once."""
    if not isinstance(sources, list) or not all(isinstance(item, str) for item in sources):
        raise ValueError(_CHANGED)
    data, proxies, copies = _index(db, owner)
    members = {item["key"]: item["members"] for item in data["groups"]}
    members.update({item["key"]: [item["tag"]] for item in data["servers"]})
    servers = {item["tag"]: item for item in data["servers"]}
    result = {}
    for key in dict.fromkeys(sources):
        if key not in members:
            raise ValueError(_CHANGED)
        for tag in members[key]:
            if tag in result:
                continue
            item, proxy = servers[tag], proxies[tag]
            if not owner or item["profile"] != owner:
                proxy = {**proxy, "name": "PROFILE-SOURCE-" + item["key"]}
            result[tag] = {"proxy": proxy, "profile": item["profile"], "raw": item["raw"], "name": item["name"]}
            if tag in copies:
                result[tag]["node"] = copies[tag]
    if not result:
        raise ValueError(_CHANGED)
    return result
