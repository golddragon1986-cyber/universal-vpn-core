"""Subscription-owned routing rules and local edits to an imported profile."""

from copy import deepcopy
from hashlib import sha256
from ipaddress import ip_address
import json
import logging
from urllib.parse import urlsplit

from profile_scenario_store import materialize_node, model_revision, policies
from service_rule_conditions import MAX_LENGTH, expression as condition_expression, parse as parse_condition
from vpn_profile_config import BITTORRENT_RULE, DNS_FAILURE, DNS_INHERIT, DNS_REJECT, POOL, profile_default_target


BUILTIN_TARGETS = ((POOL, "Пул профиля"), ("DIRECT", "DIRECT"), ("REJECT", "REJECT"))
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
    if not separator or target == DNS_INHERIT:
        return address
    route = aliases.get(target)
    return value + "#" + route if route else None


def _legacy_dns_address(address):
    # Older models stored DIRECT and unspecified with the same plain address.
    # Retain the old route until provider data can be imported again.
    return address if "#" in address or address.startswith("rcode://") else address + "#DIRECT"


def baseline_fallback(model):
    match = profile_default_target(model)
    if match in {target for target, _ in BUILTIN_TARGETS}:
        return match
    return next(("outbound:" + tag for tag, proxy in model.get("proxies", {}).items()
                 if proxy["name"] == match), match)


def _groups_from_dns_rows(rows):
    groups = []
    previous = None
    for row in sorted(rows, key=lambda row: bool(row["match"]), reverse=True):
        if not isinstance(row["address"], str):
            continue
        address, _, route = row["address"].partition("#")
        if not route:
            route = "REJECT" if address.startswith("rcode://") else "DIRECT"
        match = row["match"]
        scope = (match.removeprefix("+.") if not match or match.startswith(("+.", "geosite:"))
                 else "full:" + match)
        kind = address if address == "system" or address.startswith("rcode://") else None
        key = (scope, route, row["enabled"], kind)
        if key != previous:
            index = len(groups) + 1
            groups.append({"id": f"dns-{index}", "name": f"DNS {index}", "mode": "parallel", "addresses": [],
                           "zones": [scope] if scope else [], "route": route,
                           "enabled": row["enabled"], "fake_ip": None})
            previous = key
        if address not in groups[-1]["addresses"]:
            groups[-1]["addresses"].append(address)
    return groups


def _baseline(node, model):
    from vpn_profile_runtime import profile_rules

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
    servers = [{"match": match, "address": _dns_address(_legacy_dns_address(address), aliases), "enabled": True}
               for match, addresses in [("", dns.get("nameserver", ())),
                                         *dns.get("nameserver-policy", {}).items()]
               for address in ([addresses] if isinstance(addresses, str) else addresses)]
    return {"name": node.get("source_label") or node["proxy"]["name"],
            "rules": rules, "fallback": fallback, "dns": servers, "ipv6": bool(dns.get("ipv6")),
            "dns_groups": _groups_from_dns_rows(servers), "fake_ip": model.get("fake_ip", False)}


def effective_model(node):
    source, edits = policies(node)
    if not source or not edits:
        return source
    model = dict(source)
    targets = _targets(source)
    if "fake_ip" in edits:
        model["fake_ip"] = edits["fake_ip"]
    if "dns_groups" in edits:
        model["dns_groups"] = edits["dns_groups"]
    if "rules" in edits or "fallback" in edits:
        provider = _baseline(node, source)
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
    if "dns" in edits or "ipv6" in edits or "dns_groups" in edits:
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
            dns.update(enable=bool(servers or policy), nameserver=servers or ["system#" + DNS_INHERIT])
            if policy:
                dns["nameserver-policy"] = policy
            else:
                dns.pop("nameserver-policy", None)
        if "ipv6" in edits:
            dns["ipv6"] = edits["ipv6"]
        if "dns_groups" in edits:
            dns["enable"] = any(group["enabled"] for group in edits["dns_groups"])
        model["dns"] = dns
    return model


def _editable_rule(row):
    try:
        tree = parse_condition(row["match"], limit=None)
    except ValueError:
        tree = None
    return {**row, "conditions": tree}


def _target_labels(node, profile_name, subscription_name):
    subscription_name = subscription_name.strip()
    profile_name = profile_name.strip() or node["proxy"]["name"]
    labels = dict(BUILTIN_TARGETS)
    if subscription_name:
        labels[POOL] = f"{subscription_name} - {profile_name}"
    labels.update(("outbound:" + tag, tag) for tag in node["provider_profile"]["proxies"])
    return labels


def _unavailable_label(target):
    return "Недоступен: " + target.removeprefix("outbound:")


def scenario_name(node):
    return node.get("provider_scenario", {}).get("name") or node.get("source_label") or node["proxy"]["name"]


def scenario_summary(node, *, subscription_name):
    target = node.get("provider_scenario", {}).get("fallback")
    if not target:
        target = node.get("provider_default_route") or baseline_fallback(node["provider_profile"])
    labels = _target_labels(node, node.get("source_label") or node["proxy"]["name"], subscription_name)
    return scenario_name(node), target, labels.get(target, _unavailable_label(target))


def route_rows(node, *, subscription_name="", applied=False):
    """Describe the profile rules evaluated by the container in their own order."""
    from vpn_profile_runtime import profile_rules, running_profile_rules

    if not node or not node.get("provider_profile"):
        return []
    model = node["provider_profile"]
    aliases = {target: alias for alias, target in _targets(model).items()}
    labels = _target_labels(node, node.get("source_label") or node["proxy"]["name"], subscription_name)
    rules = running_profile_rules(node)[0] if applied else profile_rules(effective_model(node))
    rows = []
    for position, rule in enumerate(rules, 1):
        match, target = split_rule(rule)
        if target == "DIRECT":
            # The main core implements a profile's DIRECT rule as native TRANSIT.
            target = "TRANSIT"
        alias = aliases.get(target, target)
        row = _editable_rule({"position": position, "match": match, "target": target,
                              "target_label": labels.get(alias, target), "fallback": match == "MATCH"})
        rows.append(row)
        if row["fallback"]:
            break
    return rows


def editor_state(node, *, subscription_name="", include_draft=False):
    from vpn_profile_runtime import geo_asset_details

    if not node or not node.get("provider_profile"):
        return None
    if include_draft:
        from scenario_side_draft import get

        entry = get("provider", node["proxy"]["name"])
        if entry is not None and _revision(node) == entry["baseline"]:
            node = _with_edits(node, entry["edits"])
    source, edits = policies(node)
    provider = _baseline(node, source)
    settings = {**provider, **edits}
    if "dns" in edits:
        settings["dns"] = [{**row, "address": _legacy_dns_address(row["address"])} for row in edits["dns"]]
        if "dns_groups" not in edits:
            settings["dns_groups"] = _groups_from_dns_rows(settings["dns"])
    labels = _target_labels(node, provider["name"], subscription_name)
    referenced = {settings["fallback"], *(row["target"] for row in settings["rules"])}
    labels.update((target, _unavailable_label(target)) for target in sorted(referenced - labels.keys()))
    targets = [dict(id=target, label=label) for target, label in labels.items()]
    return {**settings, "targets": targets, "revision": _revision(node), "custom": bool(edits),
            "geodata": geo_asset_details(effective_model(node)),
            "rules": [_editable_rule(row) for row in settings["rules"]]}


def _revision(node):
    _, edits = policies(node)
    return sha256(json.dumps([model_revision(node), node.get("source_label"), edits],
                             sort_keys=True).encode()).hexdigest()


_DNS_FIELDS = {"id", "name", "mode", "addresses", "zones", "route", "enabled", "fake_ip"}


def scenario_document(channel, state):
    rules = []
    for row in state["rules"]:
        match = row["match"]
        rule = {"target": row["target"], "enabled": row["enabled"]}
        tree = row.get("conditions")
        try:
            structured = tree is not None and condition_expression(tree) == match
        except ValueError:
            structured = False
        if structured:
            rule["conditions"] = tree
        else:
            rule["match"] = match
        rules.append(rule)
    return {
        "id": channel,
        "revision": state["revision"],
        "name": state["name"],
        "fallback": state["fallback"],
        "dns_groups": (state["dns_groups"] if "dns_groups" in state
                       else _groups_from_dns_rows(state["dns"])),
        "fake_ip": state.get("fake_ip", False),
        "ipv6": state["ipv6"],
        "rules": rules,
        "references": {
            "targets": [row["id"] for row in state["targets"]],
            "geodata": [row["name"] for row in state["geodata"]],
        },
    }


def _check_document(payload, channel, current):
    document = scenario_document(channel, current)
    if payload.keys() != document.keys():
        raise ValueError("Проверьте поля JSON сценария подписки.")
    if payload["id"] != channel or payload["references"] != document["references"]:
        raise ValueError("ID сценария и справочные данные нельзя менять.")
    if not isinstance(payload["rules"], list) or not isinstance(payload["dns_groups"], list):
        raise ValueError("Проверьте правила и DNS-группы в JSON сценария подписки.")

    for row in payload["rules"]:
        if not isinstance(row, dict) or row.keys() not in (
                {"match", "target", "enabled"}, {"conditions", "target", "enabled"}):
            raise ValueError("Укажите условие правила в поле conditions или match.")
        if "conditions" in row:
            row["match"] = condition_expression(row["conditions"])
    if any(not isinstance(group, dict) or group.keys() != _DNS_FIELDS for group in payload["dns_groups"]):
        raise ValueError("Проверьте поля DNS-группы в JSON сценария подписки.")


def _text(value, limit, *, empty=False):
    if not isinstance(value, str) or any(ord(char) < 32 or ord(char) == 127 for char in value):
        raise ValueError("Проверьте текстовые поля сценария.")
    value = value.strip()
    if len(value) > limit or (not value and not empty):
        raise ValueError("Проверьте длину полей сценария.")
    return value


def _submitted_match(row, previous_matches):
    from service_rule_conditions import leaves, validate_native

    original = row.get("match")
    tree = row.get("conditions")
    limit = MAX_LENGTH
    previous_tree = None
    if isinstance(original, str) and original in previous_matches:
        previous_tree = previous_matches[original]
        if tree == previous_tree or "conditions" not in row:
            return original
        limit = max(limit, len(original))
    if tree is None:
        match = _text(original, MAX_LENGTH)
        tree = parse_condition(match)
    else:
        match = condition_expression(tree, limit=limit)
    inherited = list(leaves(previous_tree)) if previous_tree is not None else []
    for leaf in leaves(tree):
        if leaf["kind"] in {"NETWORK", "DST-PORT", "SRC-PORT"} and leaf not in inherited:
            validate_native(leaf)
    return match


def _validate_address(address):
    value, _, _ = address.partition("#")
    if value == "system" or address in {DNS_REJECT, DNS_FAILURE, "rcode://name_error"}:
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
    dns = payload.get("dns", current["dns"] if "dns_groups" in payload else None)
    ipv6 = payload.get("ipv6")
    fallback = payload.get("fallback")
    targets = _targets(source)
    if (not isinstance(rules, list) or len(rules) > 500 or not isinstance(dns, list) or len(dns) > 200
            or type(ipv6) is not bool or not isinstance(fallback, str)
            or (fallback not in targets and fallback != current["fallback"])):
        raise ValueError("Проверьте параметры сценария подписки.")
    previous_matches = {row["match"]: row["conditions"] for row in current["rules"]}
    previous_rules = {(row["match"], row["target"], row["enabled"]) for row in current["rules"]}
    checked_rules, checked_dns = [], []
    for row in rules:
        if not isinstance(row, dict) or type(row.get("enabled")) is not bool:
            raise ValueError("Проверьте строку правила сценария.")
        match = _submitted_match(row, previous_matches)
        target = _text(row.get("target"), 512)
        if (match, target, row["enabled"]) not in previous_rules:
            if target not in targets or (match == "PROTOCOL,bittorrent" and target != "DIRECT"):
                raise ValueError("Проверьте маршрут правила сценария.")
        checked_rules.append({"match": match, "target": target, "enabled": row["enabled"]})
    for row in dns:
        if not isinstance(row, dict) or type(row.get("enabled")) is not bool:
            raise ValueError("Проверьте строку DNS сценария.")
        match = _text(row.get("match"), 512, empty=True)
        address = _text(row.get("address"), 2048)
        if "#" not in address and not address.startswith("rcode://"):
            address = _text(address + "#" + DNS_INHERIT, 2048)
        checked = {"match": match, "address": address, "enabled": row["enabled"]}
        if checked not in current["dns"]:
            if _dns_address(address, targets) is None:
                raise ValueError("Укажите доступный маршрут DNS-сервера.")
            _validate_address(address)
        checked_dns.append(checked)
    result = {"name": name, "rules": checked_rules, "fallback": fallback, "dns": checked_dns, "ipv6": ipv6}
    if "dns_groups" in payload and payload["dns_groups"] != current["dns_groups"]:
        from dns_groups import parse_groups
        from dns_panel import _check_dns_address, parse_group_zones

        def check_route(route):
            if route != DNS_INHERIT and route not in targets:
                raise ValueError("Укажите доступный маршрут группы DNS.")

        def check_address(address):
            if address in {"system", DNS_REJECT, DNS_FAILURE, "rcode://name_error"}:
                return
            if address.startswith("quic://"):
                raise ValueError("DNS-over-QUIC поддерживается только в исходных настройках подписки.")
            _check_dns_address(address)

        result["dns_groups"] = parse_groups(payload["dns_groups"], address_check=check_address,
                                            route_check=check_route,
                                            zone_check=lambda zones: parse_group_zones(zones, allow_geosite=True))
    if "fake_ip" in payload:
        if type(payload["fake_ip"]) is not bool:
            raise ValueError("Проверьте настройку FakeIP.")
        result["fake_ip"] = payload["fake_ip"]
    return result


def _read_payload(raw):
    try:
        payload = json.loads(raw)
    except ValueError as error:
        raise ValueError("Некорректные данные сценария подписки.") from error
    if not isinstance(payload, dict):
        raise ValueError("Некорректные данные сценария подписки.")
    return payload


def _profile_node(db, channel):
    node = next((entry for entry in db["nodes"] if entry["proxy"]["name"] == channel), None)
    if node is None or not node.get("provider_profile"):
        raise ValueError("Профиль подписки не найден.")
    return node


def _with_edits(node, edits):
    result = dict(node)
    materialize_node(result)
    if edits:
        result["provider_scenario"] = edits
    else:
        result.pop("provider_scenario", None)
    return result


def _build_edits(node, payload, *, document=False):
    current = editor_state(node)
    if payload.get("revision") != current["revision"]:
        raise ValueError("Профиль подписки изменился. Откройте редактор заново.")
    if document:
        _check_document(payload, node["proxy"]["name"], current)
    if payload.get("reset") is True:
        return {}
    source, existing = policies(node)
    baseline = _baseline(node, source)
    edited = _validate(payload, current, source)
    edits = {key: value for key, value in edited.items() if value != baseline[key]}
    if "dns_groups" not in edited and "dns_groups" in existing:
        edits["dns_groups"] = current["dns_groups"]
    return edits


def stage_save(channel, raw, *, document=False):
    import proxy_manager as manager
    from scenario_json_ui import parse_document
    from scenario_side_draft import get, put
    from vpn_clients import LOCK

    payload = parse_document(raw) if document else _read_payload(raw)
    with LOCK:
        node = _profile_node(manager.read(), channel)
        baseline = _revision(node)
        entry = get("provider", channel)
        if entry is not None and entry["baseline"] != baseline:
            raise ValueError("Профиль подписки изменился после создания черновика.")
        preview = node if entry is None else _with_edits(node, entry["edits"])
        edits = _build_edits(preview, payload, document=document)
        effective_model(_with_edits(node, edits))
        value = None if edits == policies(node)[1] else {"baseline": baseline, "edits": edits}
        put("provider", channel, value)
    return "Изменения сценария подписки сохранены в черновике."


def prepare_draft_apply(db, entries):
    """Promote validated overrides on the current profiles in a working copy."""
    updates = []
    for channel, entry in entries.items():
        node = _profile_node(db, channel)
        if _revision(node) != entry["baseline"]:
            raise ValueError("Профиль подписки изменился после создания черновика.")
        if entry["edits"] != policies(node)[1]:
            update = _with_edits(node, entry["edits"])
            effective_model(update)
            updates.append((node, update))
    for node, update in updates:
        node.clear()
        node.update(update)
    return [node for node, _ in updates]


def save(channel, raw):
    import proxy_manager as manager
    from vpn_clients import LOCK
    from vpn_profile_runtime import apply_profile_updates

    payload = _read_payload(raw)
    with LOCK:
        old = manager.read()
        db = deepcopy(old)
        node = _profile_node(db, channel)
        edits = _build_edits(node, payload)
        if edits == policies(node)[1]:
            return "Сценарий подписки уже сохранён."
        update = _with_edits(node, edits)
        node.clear()
        node.update(update)
        apply_profile_updates(db, (node,), validate_scenario=True)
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
