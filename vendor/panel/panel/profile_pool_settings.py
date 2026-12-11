"""Sparse local edits to the selection policy of one imported server group."""

from ipaddress import ip_address
import re
from urllib.parse import urlsplit


_INVALID = "Проверьте параметры отбора серверов."
_ADDRESS = "Укажите публичный HTTP или HTTPS-адрес без логина, пароля и фрагмента."


def selected_model(model, settings):
    """Resolve a local group only inside its original imported profile."""
    group = (settings or {}).get("group")
    if not isinstance(group, str) or not group or group == model["policy"].get("balancer_tag"):
        return model
    alternate = model.get("pool_groups", {}).get(group)
    if not alternate or alternate["policy"].get("balancer_tag") != group:
        return model
    return {**model, "policy": alternate["policy"], "fallback_target": alternate.get("fallback_target", "REJECT")}


def members(model, group):
    policy = model.get("policy") or {}
    if not isinstance(group, str) or not group or group != policy.get("balancer_tag"):
        return []
    proxies = model.get("proxies") or {}
    return list(dict.fromkeys(tag for tag in policy.get("candidate_tags", ())
                              if isinstance(tag, str) and tag and isinstance(proxies.get(tag), dict)))


def checked_sources(keys, *, allow_empty=False):
    if (not isinstance(keys, list) or (not keys and not allow_empty)
            or any(not isinstance(key, str) or not key.strip() for key in keys)):
        raise ValueError("Выберите группу или сервер.")
    return list(dict.fromkeys(keys))


def with_sources(model, owner, keys, db, *, strict=False):
    """Resolve references in memory. Keep the provider's original outbounds for rules and DNS."""
    if not keys:
        return model
    from profile_pool_sources import defaults, resolve

    try:
        selected = resolve(db, owner, keys)
    except ValueError:
        if strict:
            raise
        # A disappeared source must not silently route through the provider's default candidates.
        selected = {}
    tags = list(selected)
    policy = model["policy"]
    fallback = policy.get("fallback_tag", "")
    if fallback not in selected:
        fallback = ""
    probe = dict(policy.get("probe", {}))
    if any(item["profile"] != owner for item in selected.values()) and not public_address(policy):
        probe["url"] = defaults()["probe"]["url"]
    proxies = {**model["proxies"], **{tag: item["proxy"] for tag, item in selected.items()}}
    weights = policy.get("cost_by_tag", {})
    policy = {**policy, "candidate_tags": tags, "observe_tags": tags, "probe": probe,
              "expected": min(len(tags), policy.get("expected", 0)),
              "cost_by_tag": {tag: weights[tag] for tag in tags if tag in weights},
              "fallback_tag": fallback, "sources": keys,
              "profile_labels": {tag: item["name"] for tag, item in selected.items()}}
    return {**model, "policy": policy, "proxies": proxies,
            "fallback_target": proxies[fallback]["name"] if fallback else "REJECT"}


def public_address(policy):
    """Show plain probe endpoints but never return provider tokens or private paths."""
    address = policy.get("probe", {}).get("url", "")
    if not address or policy.get("custom_probe_address"):
        return address
    try:
        _check_address(address)
        url = urlsplit(address)
    except ValueError:
        return ""
    if url.query or url.path not in ("", "/", "/generate_204", "/gen_204", "/generate204",
                                      "/health", "/healthz", "/ping", "/connecttest.txt",
                                      "/hotspot-detect.html", "/success.txt"):
        return ""
    return address


def values(policy):
    """Public editor data. The provider may carry a token in the probe URL."""
    probe = policy.get("probe") or {}
    return {
        "interval": probe.get("interval_seconds", 120),
        "timeout_ms": max(1, min(60000, round(probe.get("timeout_seconds", 5) * 1000))),
        "sampling": min(128, probe.get("sampling", 1)),
        "parallel": probe.get("parallel", 4),
        "mode": "burst" if probe.get("mode") == "burst" else "simple",
        "expected": policy.get("expected", 0), "max_rtt_ms": policy.get("max_rtt_ms", 0),
        "tolerance": round(policy.get("tolerance", 0) * 100, 10),
        "baselines": list(policy.get("baselines_ms", ())), "costs": dict(policy.get("cost_by_tag", {})),
        "fallback": policy.get("fallback_tag") or "",
        "address": public_address(policy),
    }


def _check_address(address):
    if (not isinstance(address, str) or len(address) > 2048
            or re.search(r'[\s\x00-\x1f\x7f#<>"\\]|%0[0ad]', address, re.I)):
        raise ValueError(_ADDRESS)
    if not address:
        return
    try:
        url = urlsplit(address)
        host = (url.hostname or "").rstrip(".")
        if (url.scheme not in ("http", "https") or not host or url.username is not None
                or url.port == 0 or url.netloc.endswith(":") or "%" in host):
            raise ValueError
        try:
            ip = ip_address(host)
        except ValueError:
            # Reject local names and alternate IPv4 spellings such as 127.1.
            host = host.encode("idna").decode("ascii").lower()
            if (not re.fullmatch(r"(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z](?:[a-z0-9-]*[a-z0-9])?", host)
                    or host.endswith((".localhost", ".local", ".localdomain", ".lan", ".internal", ".home.arpa"))):
                raise ValueError
        else:
            if not ip.is_global or ip.is_multicast:
                raise ValueError
    except ValueError:
        raise ValueError(_ADDRESS) from None


def _number(value, low, high, *, integer=False):
    if type(value) not in ((int,) if integer else (int, float)) or not low <= value <= high:
        raise ValueError(_INVALID)


def checked_field(kind, value):
    """Validate shared template fields without reading the live subscription."""
    if kind == "probe_url":
        _check_address(value)
    elif kind == "fallback":
        if not isinstance(value, str):
            raise ValueError(_INVALID)
    elif kind == "weights":
        if not isinstance(value, dict) or not all(isinstance(k, str) and k for k in value):
            raise ValueError(_INVALID)
        for weight in value.values():
            _number(weight, 0, 1_000_000)
            if not weight:
                raise ValueError(_INVALID)
    elif kind == "delays":
        if not isinstance(value, list) or len(value) > 64:
            raise ValueError(_INVALID)
        for delay in value:
            _number(delay, 0, 60000)
            if not delay:
                raise ValueError(_INVALID)
    else:
        raise ValueError(_INVALID)
    return value


def _vpn(model, tag):
    proxy = model.get("proxies", {}).get(tag)
    return (isinstance(proxy, dict)
            and str(proxy.get("type")).lower() not in ("direct", "reject", "freedom", "blackhole"))


def make_settings(model, group, submitted):
    tags = members(model, group)
    if not tags:
        raise ValueError("Группа серверов изменилась. Обновите страницу.")
    base = values(model["policy"])
    if not isinstance(submitted, dict) or submitted.keys() - base.keys():
        raise ValueError(_INVALID)
    if not submitted:
        return None
    data = {**base, **submitted}
    _number(data["interval"], 1, 86400)
    _number(data["timeout_ms"], 1, 60000, integer=True)
    _number(data["sampling"], 1, 128, integer=True)
    _number(data["parallel"], 1, 16, integer=True)
    _number(data["expected"], 0, len(tags), integer=True)
    _number(data["max_rtt_ms"], 0, 60000)
    _number(data["tolerance"], 0, 100)
    checked_field("probe_url", data["address"])
    if not data["address"]:
        data["address"] = base["address"]
    fallback = data["fallback"]
    if (data["mode"] not in ("burst", "simple") or not isinstance(fallback, str)
            or fallback and fallback != base["fallback"] and (fallback not in tags or not _vpn(model, fallback))):
        raise ValueError(_INVALID)
    checked_field("delays", data["baselines"])
    costs = checked_field("weights", data["costs"])
    if costs.keys() - set(tags):
        raise ValueError(_INVALID)
    edits = {key: value for key, value in data.items() if value != base[key]}
    if "costs" in edits:
        # A null delta removes an upstream weight. Other weights follow future feeds.
        original = base["costs"]
        edits["costs"] = {tag: costs.get(tag) for tag in tags if costs.get(tag) != original.get(tag)}
    return {"group": group, "values": edits} if edits else None


def effective(model, settings):
    policy = model["policy"]
    if not settings or not (tags := members(model, settings.get("group"))):
        return policy
    edits = settings.get("values", {})
    probe = dict(policy.get("probe", {}))
    for key, target in (("mode", "mode"), ("sampling", "sampling"), ("interval", "interval_seconds"),
                        ("parallel", "parallel")):
        if key in edits:
            probe[target] = edits[key]
    if "timeout_ms" in edits:
        probe["timeout_seconds"] = edits["timeout_ms"] / 1000
    result = {**policy, "probe": probe, "candidate_tags": tags}
    if address := edits.get("address"):
        _check_address(address)
        probe["url"] = address
        result["custom_probe_address"] = True
    result["expected"] = min(len(tags), edits.get("expected", policy.get("expected", 0)))
    if "max_rtt_ms" in edits:
        result["max_rtt_ms"] = edits["max_rtt_ms"]
    if "tolerance" in edits:
        result["tolerance"] = edits["tolerance"] / 100
    if "baselines" in edits:
        result["baselines_ms"] = list(edits["baselines"])
    costs = {**policy.get("cost_by_tag", {}), **edits.get("costs", {})}
    result["cost_by_tag"] = {tag: costs[tag] for tag in tags if costs.get(tag) is not None}
    if "fallback" in edits:
        fallback = edits["fallback"]
        if fallback and (fallback not in tags or not _vpn(model, fallback)):
            fallback = policy.get("fallback_tag")
        if fallback and _vpn(model, fallback):
            result["fallback_tag"] = fallback
        else:
            result.update(fallback_tag="", reject_fallback=True)
    return result
