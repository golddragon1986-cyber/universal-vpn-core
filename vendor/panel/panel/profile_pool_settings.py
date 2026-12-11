"""Sparse local edits to the selection policy of one imported server group."""

from ipaddress import ip_address
import re
from urllib.parse import urlsplit


_INVALID = "Проверьте параметры отбора серверов."
_ADDRESS = "Укажите публичный HTTP или HTTPS-адрес без логина, пароля и фрагмента."


def members(model, group):
    policy = model.get("policy") or {}
    if not isinstance(group, str) or not group or group != policy.get("balancer_tag"):
        return []
    proxies = model.get("proxies") or {}
    return list(dict.fromkeys(tag for tag in policy.get("candidate_tags", ())
                              if isinstance(tag, str) and tag and isinstance(proxies.get(tag), dict)))


def values(policy):
    """Public editor data. The provider may carry a token in the probe URL."""
    probe = policy.get("probe") or {}
    return {
        "interval": probe.get("interval_seconds", 120),
        "timeout_ms": max(1, min(60000, round(probe.get("timeout_seconds", 5) * 1000))),
        "sampling": min(128, probe.get("sampling", 1)),
        "mode": "burst" if probe.get("mode") == "burst" else "simple",
        "expected": policy.get("expected", 0), "max_rtt_ms": policy.get("max_rtt_ms", 0),
        "tolerance": round(policy.get("tolerance", 0) * 100, 10),
        "baselines": list(policy.get("baselines_ms", ())), "costs": dict(policy.get("cost_by_tag", {})),
        "fallback": policy.get("fallback_tag") or "",
        "address": probe["url"] if policy.get("custom_probe_address") else "",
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
    _number(data["expected"], 0, len(tags), integer=True)
    _number(data["max_rtt_ms"], 0, 60000)
    _number(data["tolerance"], 0, 100)
    _check_address(data["address"])
    fallback = data["fallback"]
    if (data["mode"] not in ("burst", "simple") or not isinstance(fallback, str)
            or fallback and fallback != base["fallback"] and (fallback not in tags or not _vpn(model, fallback))):
        raise ValueError(_INVALID)
    baselines, costs = data["baselines"], data["costs"]
    if (not isinstance(baselines, list) or len(baselines) > 64
            or not isinstance(costs, dict) or costs.keys() - set(tags)):
        raise ValueError(_INVALID)
    for numbers, limit in ((baselines, 60000), (costs.values(), 1_000_000)):
        for value in numbers:
            _number(value, 0, limit)
            if not value:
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
    for key, target in (("mode", "mode"), ("sampling", "sampling"), ("interval", "interval_seconds")):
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
