"""Preview and detach a subscription routing policy without copying VPN credentials."""

from dataclasses import dataclass
from hashlib import sha256
from html import escape
import json

from provider_priority import scenario_id
from ui_i18n import text
from vpn_profile_config import DNS_INHERIT, POOL


@dataclass
class ScenarioCopy:
    name: str
    revision: str
    values: dict
    rules: list
    warnings: list


def _route(target, *, dns=False):
    if target == "DIRECT":
        # Match provider_priority.priority_rules, including its final MATCH.
        return "DIRECT" if dns else "TRANSIT"
    if target == "REJECT" and not dns:
        return "REJECT"
    if target == POOL or target.startswith("outbound:"):
        return "SELECTOR"
    raise ValueError("Маршрут подписки нельзя перенести в обычный сценарий.")


def _copy_dns(state, warnings):
    from dns_panel import _check_dns_address, parse_group_zones, read_settings
    from scenario_manual_json import _dns

    groups, skipped = [], []
    for position, group in enumerate(state["dns_groups"], 1):
        target = group["route"]
        if target == DNS_INHERIT:
            target = state["fallback"]
        try:
            route = _route(target, dns=True)
            addresses = []
            for address in group["addresses"]:
                if address == "system" or address.startswith(("rcode://", "quic://")):
                    continue
                try:
                    _check_dns_address(address)
                except ValueError:
                    continue
                addresses.append(address)
            zones = [zone for zone in group["zones"] if not zone.lower().startswith("geosite:")]
            if not addresses or (group["zones"] and not zones):
                skipped.append(position)
                continue
            groups.append({**group, "route": route, "addresses": addresses, "zones": parse_group_zones(zones)})
            if zones != group["zones"] or addresses != group["addresses"]:
                skipped.append(position)
        except ValueError:
            skipped.append(position)
    if skipped:
        warnings.append(text("Не все настройки DNS можно перенести. Проверьте группы №") + " " +
                        ", ".join(map(str, skipped)) + ". " +
                        text("Копия пропустит зоны GeoSite, специальные ответы и неподдерживаемые серверы DNS."))
    if not any(group["enabled"] for group in groups):
        if not groups and not state["fake_ip"]:
            warnings.append(text("Сценарий будет использовать общие DNS."))
            return None
        # A manual scenario needs an enabled group to carry an explicit FakeIP mode.
        shared = read_settings(shared=True)["groups"]
        occupied = {group["id"] for group in groups}
        for index, group in enumerate(shared, 1):
            ident = group["id"]
            while ident in occupied:
                ident = f"shared-{index}"
                index += 1
            occupied.add(ident)
            groups.append({**group, "id": ident})
        warnings.append(text("Для сохранения режима FakeIP будут добавлены общие DNS-группы."))
    return _dns({"fake_ip": state["fake_ip"], "groups": groups})


def prepare(db, original):
    from profile_scenario_store import materialize_node
    from scenario_side_draft import get
    from service_rule_conditions import validate_native
    from vpn_provider_scenario import _revision, editor_state

    node = next((dict(entry) for entry in db.get("nodes", ()) if entry.get("provider_profile")
                 and entry.get("subscription") in db.get("subscriptions", {}) and scenario_id(entry) == original), None)
    if node is None:
        raise ValueError("Профиль подписки не найден.")
    # Resolve compact storage only for the requested profile, once per preview or save.
    materialize_node(node)
    entry = get("provider", node["proxy"]["name"])
    if entry is not None and entry["baseline"] != _revision(node):
        raise ValueError("Профиль подписки изменился после создания черновика.")
    state = editor_state(node, include_draft=True)
    rules, skipped, warnings = [], [], []
    for position, row in enumerate(state["rules"], 1):
        try:
            validate_native(row["conditions"])
            target = _route(row["target"])
        except ValueError:
            skipped.append(position)
            continue
        name = row.get("name") or f'{position}. {row["match"]}'
        rules.append({"name": name[:100], "target": target, "conditions": row["conditions"],
                      "enabled": row["enabled"], "scenario_custom": True, "routeros_export": False})
    if skipped:
        warnings.append(text("Обычный редактор не поддерживает эти правила. Копия пропустит правила №")
                        + " " + ", ".join(map(str, skipped)) + ".")
    values = {"base": "custom", "fallback": _route(state["fallback"])}
    if dns := _copy_dns(state, warnings):
        values["dns"] = dns
    if state["ipv6"]:
        warnings.append(text("Для IPv6 будут действовать общие настройки DNS."))
    if node["provider_profile"].get("geo_sources"):
        warnings.append(text("Категории GeoIP и GeoSite будут использовать общие базы панели. Проверьте их состав."))
    if node["provider_profile"].get("hosts") or node["provider_profile"].get("sniffer"):
        warnings.append(text("Настройки hosts и анализ трафика из профиля не копируются."))
    revision = sha256(json.dumps([original, state["revision"], values], sort_keys=True).encode()).hexdigest()
    return ScenarioCopy(state["name"], revision, values, rules, warnings)


def render_preview(settings, db, original, label):
    from scenario_panel import copy_name, field

    cancel = f'<button type="button" data-scenario-dismiss>{text("Отмена")}</button>'
    try:
        source = prepare(db, original)
    except (ValueError, OSError) as exc:
        message = str(exc) if isinstance(exc, ValueError) else "Не удалось прочитать сценарий подписки."
        return f'<section class="panel"><p role="alert">{escape(text(message))}</p>{cancel}</section>'
    name = escape(copy_name(settings, source.name))
    rules = len(source.rules)
    dns = source.values.get("dns", {})
    warnings = "".join(f"<li>{escape(note)}</li>" for note in source.warnings)
    return (
        '<form method="post" class="panel scenario-settings-panel">'
        + field("action", "scenario_clone") + field("scenario", original) + field("clone_revision", source.revision)
        + f'<h2>{text("Клонировать сценарий подписки")} · {escape(source.name)}</h2>'
        + f'<label>{text("Название сценария")}<input name="name" maxlength="100" required value="{name}"></label>'
        + f'<p>{text("Правила")} · {rules} &nbsp; {text("DNS-группы")} · {len(dns.get("groups", []))}'
        + f' &nbsp; FakeIP · {text("Включено" if dns.get("fake_ip") else "Отключено")}</p>'
        + f'<p>{text("Маршрут по умолчанию")} · {escape(label(source.values["fallback"]))}</p>'
        + '<p>' + text("В копии серверы и пул VPN заменит основной маршрут. Прямой трафик пойдёт через контейнер (TRANSIT). Прямые запросы DNS сохранят DIRECT.") + '</p>'
        + '<p>' + text("Копия сохранится в черновике. Обновления подписки её не изменят.") + '</p>'
        + (f'<ul role="alert">{warnings}</ul>' if warnings else '')
        + '<p data-import-status role="status"></p><div class="scenario-actions">' + cancel
        + f'<button type="submit">{text("Клонировать")}</button></div></form>'
    )
