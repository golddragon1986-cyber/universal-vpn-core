"""Subscription-owned routing rules and local edits to an imported profile."""

from copy import deepcopy
from hashlib import sha256
from ipaddress import ip_address
import json
import logging
from urllib.parse import urlsplit

from vpn_profile_config import BITTORRENT_RULE, POOL


BUILTIN_TARGETS = ((POOL, "Пул профиля"), ("DIRECT", "DIRECT"), ("REJECT", "REJECT"))
MATCH_TYPES = frozenset({
    "DOMAIN", "DOMAIN-SUFFIX", "DOMAIN-KEYWORD", "DOMAIN-REGEX", "GEOSITE",
    "GEOIP", "SRC-GEOIP", "IP-CIDR", "IP-CIDR6", "SRC-IP-CIDR", "NETWORK",
    "DST-PORT", "SRC-PORT", "PROTOCOL",
})
LOG = logging.getLogger(__name__)


def split_rule(rule):
    base = rule.removesuffix(",no-resolve")
    match, target = base.rsplit(",", 1)
    return match + rule[len(base):], target


def _rule(match, target):
    base = match.removesuffix(",no-resolve")
    return base + "," + target + match[len(base):]


def _targets(model):
    # Keep local overrides attached to provider tags when the feed reorders outbounds.
    return {**{target: target for target, _ in BUILTIN_TARGETS},
            **{"outbound:" + tag: proxy["name"] for tag, proxy in model["proxies"].items()}}


def _dns_address(address, aliases):
    value, separator, target = address.partition("#")
    if not separator:
        return value
    target = aliases.get(target)
    return value + "#" + target if target else None


def _baseline(node):
    from vpn_profile_runtime import profile_rules

    model = node["provider_profile"]
    aliases = {target: key for key, target in _targets(model).items()}
    rules = []
    fallback = POOL
    for rule in profile_rules(model, bittorrent=True):
        match, target = split_rule(rule)
        if match == "MATCH":
            fallback = aliases[target]
            break
        rules.append({"match": match, "target": aliases[target], "enabled": True})
    dns = model.get("dns") or {}
    servers = [{"match": match, "address": _dns_address(address, aliases), "enabled": True}
               for match, addresses in [("", dns.get("nameserver", ())),
                                         *dns.get("nameserver-policy", {}).items()]
               for address in addresses]
    return {"name": node.get("source_label") or node["proxy"]["name"],
            "rules": rules, "fallback": fallback, "dns": servers, "ipv6": bool(dns.get("ipv6"))}


def effective_model(node):
    source = node.get("provider_profile")
    edits = node.get("provider_scenario")
    if not source or not edits:
        return source
    model = dict(source)
    targets = _targets(source)
    if "rules" in edits or "fallback" in edits:
        provider = _baseline(node)
        settings = {**provider, **edits}
        rules, bittorrent = [], []
        for row in settings["rules"]:
            target = targets.get(row["target"])
            if not row["enabled"] or target is None:
                continue
            rule = _rule(row["match"], target)
            if rule == BITTORRENT_RULE:
                bittorrent.append(len(rules) + len(bittorrent))
            else:
                rules.append(rule)
        fallback = targets.get(settings["fallback"]) or targets[provider["fallback"]]
        omitted = [rule for rule in source.get("omitted_rules", ()) if rule != "bittorrent"]
        if bittorrent:
            omitted.append("bittorrent")
        model.update(rules=rules, default_target=fallback, bittorrent_positions=bittorrent,
                     omitted_rules=omitted)
    if "dns" in edits or "ipv6" in edits:
        dns = dict(source.get("dns") or {})
        if "dns" in edits:
            servers, policy = [], {}
            for row in edits["dns"]:
                address = _dns_address(row["address"], targets)
                if not row["enabled"] or address is None:
                    continue
                if row["match"]:
                    policy.setdefault(row["match"], []).append(address)
                else:
                    servers.append(address)
            dns.update(enable=bool(servers or policy), nameserver=servers or ["system"])
            if policy:
                dns["nameserver-policy"] = policy
            else:
                dns.pop("nameserver-policy", None)
        if "ipv6" in edits:
            dns["ipv6"] = edits["ipv6"]
        model["dns"] = dns
    return model


def editor_state(node):
    from vpn_profile_runtime import geo_asset_details

    if not node or not node.get("provider_profile"):
        return None
    source = node["provider_profile"]
    provider = _baseline(node)
    edits = node.get("provider_scenario", {})
    settings = {**provider, **edits}
    targets = [dict(id=target, label=label) for target, label in BUILTIN_TARGETS]
    targets += [dict(id="outbound:" + tag, label=tag) for tag in source["proxies"]]
    known = {row["id"] for row in targets}
    referenced = {settings["fallback"], *(row["target"] for row in settings["rules"])}
    targets += [dict(id=target, label="Недоступен: " + target.removeprefix("outbound:"))
                for target in sorted(referenced - known)]
    revision = sha256(json.dumps([provider, edits, list(source["proxies"])], sort_keys=True).encode()).hexdigest()
    return {**settings, "targets": targets, "revision": revision, "custom": bool(edits),
            "geodata": geo_asset_details(effective_model(node))}


def _text(value, limit, *, empty=False):
    if not isinstance(value, str) or any(ord(char) < 32 or ord(char) == 127 for char in value):
        raise ValueError("Проверьте текстовые поля сценария.")
    value = value.strip()
    if len(value) > limit or (not value and not empty):
        raise ValueError("Проверьте длину полей сценария.")
    return value


def _children(value):
    if not value.startswith("(") or not value.endswith(")"):
        raise ValueError("Проверьте скобки в условии Mihomo.")
    parts = []
    depth, start = 0, 0
    value = value[1:-1]
    for index, char in enumerate(value):
        if char == "(":
            depth += 1
        elif char == ")":
            depth -= 1
            if depth < 0:
                raise ValueError("Проверьте скобки в условии Mihomo.")
        elif char == "," and depth == 0:
            parts.append(value[start:index].strip())
            start = index + 1
    parts.append(value[start:].strip())
    if depth or any(not part.startswith("(") or not part.endswith(")") for part in parts):
        raise ValueError("Проверьте скобки в условии Mihomo.")
    return [part[1:-1].strip() for part in parts]


def _validate_match(match, depth=0):
    kind, separator, value = match.partition(",")
    if not separator or not value or depth > 12:
        raise ValueError("Проверьте формат условия Mihomo.")
    if kind in {"AND", "OR", "NOT"}:
        children = _children(value)
        if (kind == "NOT" and len(children) != 1) or (kind != "NOT" and len(children) < 2):
            raise ValueError("Проверьте количество условий в правиле Mihomo.")
        for child in children:
            _validate_match(child, depth + 1)
        return
    base = value.removesuffix(",no-resolve")
    if kind not in MATCH_TYPES or not base or "," in base:
        raise ValueError("Условие этого типа недоступно для сценария подписки.")
    if kind == "PROTOCOL" and (depth or value != "bittorrent"):
        raise ValueError("BitTorrent можно использовать только как отдельное условие.")


def _validate_address(address):
    value, _, _ = address.partition("#")
    if value == "system":
        return
    try:
        ip_address(value)
    except ValueError:
        pass
    else:
        return
    parsed = urlsplit(value if "://" in value else "//" + value)
    if (parsed.scheme not in {"", "udp", "tcp", "tls", "https", "quic"} or not parsed.hostname
            or parsed.username or parsed.password or any(char.isspace() for char in value)
            or (not parsed.scheme and (parsed.path or parsed.query))):
        raise ValueError("Укажите адрес DNS-сервера или system.")
    port = parsed.port
    if port == 0:
        raise ValueError("Укажите допустимый порт DNS-сервера.")


def _validate(payload, current, source):
    name = _text(payload.get("name"), 100)
    rules = payload.get("rules")
    dns = payload.get("dns")
    ipv6 = payload.get("ipv6")
    fallback = payload.get("fallback")
    targets = _targets(source)
    if (not isinstance(rules, list) or len(rules) > 500 or not isinstance(dns, list) or len(dns) > 200
            or type(ipv6) is not bool or not isinstance(fallback, str)
            or (fallback not in targets and fallback != current["fallback"])):
        raise ValueError("Проверьте параметры сценария подписки.")
    checked_rules, checked_dns = [], []
    for row in rules:
        if not isinstance(row, dict) or type(row.get("enabled")) is not bool:
            raise ValueError("Проверьте строку правила сценария.")
        match = _text(row.get("match"), 4096)
        target = _text(row.get("target"), 512)
        checked = {"match": match, "target": target, "enabled": row["enabled"]}
        if checked not in current["rules"]:
            _validate_match(match)
            if target not in targets or (match == "PROTOCOL,bittorrent" and target != "DIRECT"):
                raise ValueError("Проверьте маршрут правила сценария.")
        checked_rules.append(checked)
    for row in dns:
        if not isinstance(row, dict) or type(row.get("enabled")) is not bool:
            raise ValueError("Проверьте строку DNS сценария.")
        match = _text(row.get("match"), 512, empty=True)
        address = _text(row.get("address"), 2048)
        checked = {"match": match, "address": address, "enabled": row["enabled"]}
        if checked not in current["dns"]:
            if _dns_address(address, targets) is None:
                raise ValueError("Укажите доступный маршрут DNS-сервера.")
            _validate_address(address)
        checked_dns.append(checked)
    return {"name": name, "rules": checked_rules, "fallback": fallback, "dns": checked_dns, "ipv6": ipv6}


def save(channel, raw):
    import proxy_manager as manager
    from vpn_clients import LOCK
    from vpn_profile_runtime import ensure

    try:
        payload = json.loads(raw)
    except ValueError as error:
        raise ValueError("Некорректные данные сценария подписки.") from error
    if not isinstance(payload, dict):
        raise ValueError("Некорректные данные сценария подписки.")
    with LOCK:
        old = manager.read()
        db = deepcopy(old)
        node = next((entry for entry in db["nodes"] if entry["proxy"]["name"] == channel), None)
        current = editor_state(node)
        if current is None:
            raise ValueError("Профиль подписки не найден.")
        if payload.get("revision") != current["revision"]:
            raise ValueError("Профиль подписки изменился. Откройте редактор заново.")
        edits = {}
        if payload.get("reset") is not True:
            baseline = _baseline(node)
            edited = _validate(payload, current, node["provider_profile"])
            edits = {key: value for key, value in edited.items() if value != baseline[key]}
        if edits == node.get("provider_scenario", {}):
            return "Сценарий подписки уже сохранён."
        if edits:
            node["provider_scenario"] = edits
        else:
            node.pop("provider_scenario", None)
        ensure(node)
        try:
            manager.put(manager.DB, db)
            manager.sync()
        except Exception as error:
            try:
                manager.put(manager.DB, old)
                manager.sync()
            except Exception:
                LOG.exception("Не удалось восстановить предыдущий сценарий подписки")
            raise ValueError("Не удалось применить сценарий подписки.") from error
    return "Сценарий подписки сохранён."
