"""Routing presets staged by the quick setup wizard."""
import json
import re

BLOCKED = {"blocked-from-ru": "domain", "blocked-for-ru": "domain", "telegram-ip": "ipcidr"}
PRESETS = {"all", "blocked", "outside-ru", "custom"}
OUTSIDE_RU_DIRECT_SUFFIXES = (
    "ru", "su", "рф", "рус", "москва", "дети", "онлайн", "сайт", "ком", "орг",
)
RULES = ("  # BEGIN QUICK SCENARIO", "  # END QUICK SCENARIO")
DNS = ("    # BEGIN QUICK SCENARIO DNS", "    # END QUICK SCENARIO DNS")


def stage(scenario, report):
    from routing_panel import read_settings, write_settings
    if scenario not in PRESETS:
        raise ValueError("Неизвестный сценарий маршрутизации")
    report("Подготовка сценария")
    settings = read_settings()
    if scenario != "custom" and settings["main_proxy"] in {"DIRECT", "TRANSIT", "REJECT"}:
        raise ValueError("Выберите VPN или балансировщик как основной маршрут")
    remove_legacy_ip_rule()
    if scenario == "blocked":
        prepare_blocked(report)
        settings["services_enabled"] = True
    report("Сохранение сценария в черновик")
    settings["quick_scenario"] = scenario
    write_settings(settings)
    return "Сценарий сохранён в черновик"


def remove_legacy_ip_rule():
    """Drop the draft-only rule made by the original blocked preset."""
    from configuration_draft import active_bytes
    from geodata_panel import entries
    from geodata_service_files import remove_providers
    from service_routes_panel import GEO_INLINE_FIELDS, geo_sources, read_services, write_services

    name = "blocked-from-ru-ip"
    items = read_services()
    rule = next((row for row in items if row["name"].casefold() == name), None)
    if not rule or rule.get("target") != "SELECTOR" or any(rule.get(field) for field in GEO_INLINE_FIELDS):
        return
    active = json.loads(active_bytes("service-routes.json") or b"[]")
    if any(row["name"].casefold() == name or row.get("id") == rule.get("id") for row in active):
        return

    refs = geo_sources(rule)
    # The old preset set whole_file explicitly; the manual import may use the same source.
    if len(refs) != 1 or not refs[0].get("whole_file") or refs[0].get("category") != "*":
        return
    source = entries().get(refs[0].get("id"), {})
    if source.get("behavior") != "ipcidr" or source.get("name", "").strip().casefold() != name:
        return
    items.remove(rule)
    write_services(items)
    remove_providers(rule.get("geo_sets", []))


def prepare_blocked(report):
    import geodata_panel as geo
    import service_routes_panel as service
    from geodata_service_files import remove_providers

    items = service.read_services()
    sources = geo.entries()
    selected = {}
    for name, behavior in BLOCKED.items():
        matches = [(sid, row) for sid, row in sources.items() if str(row.get("name", "")).strip().casefold() == name]
        if name == "telegram-ip" and not matches:
            continue
        if len(matches) != 1 or matches[0][1].get("behavior") != behavior:
            raise ValueError(f"Нужен один источник GeoDAT «{name}» типа {behavior}")
        selected[name] = matches[0]

    created, obsolete = [], []
    try:
        for name, (sid, source) in selected.items():
            def step(message):
                report(f"{name} · {message}")
            if source.get("url"):
                step("Скачивание GeoDAT")
                geo.handle({"operation": "refresh", "id": sid, "token": geo.TOKEN}, progress=step)
            step("Формирование правила")
            rules, providers = service.geo_service_rules(sid, "*", file_based=True, report=step)
            created.extend(providers)
            item = next((row for row in items if row["name"].casefold() == name), None)
            if item is None:
                item = {}
                items.append(item)
            obsolete.extend(item.pop("geo_sets", []))
            item.pop("geo_source", None)
            item.pop("geo_inline", None)
            for field in service.GEO_INLINE_FIELDS:
                item[field] = rules.get(field, [])
            item.update(name=name, enabled=True, target="SELECTOR", geo_sets=providers,
                        geo_count=rules.get("geo_count", 0),
                        geo_sources=[{"id": sid, "category": "*", "file_based": bool(providers), "whole_file": True}])
        report("Сохранение правил в черновик")
        service.write_services(items)
    except Exception:
        remove_providers(created)
        raise
    remove_providers(set(obsolete) - set(created))


def service_rows(items):
    from routing_panel import read_settings
    scenario = read_settings().get("quick_scenario")
    if scenario == "blocked":
        return [row for row in items if row["name"].casefold() in BLOCKED]
    if scenario in {"all", "outside-ru"}:
        return []
    return items


def outside_ru_suffix_rules(action):
    return [
        f"DOMAIN-SUFFIX,{suffix.encode('idna').decode('ascii')},{action}"
        for suffix in OUTSIDE_RU_DIRECT_SUFFIXES
    ]


def compose(text, settings):
    for begin, end in (RULES, DNS):
        text = re.sub(r"(?ms)^" + re.escape(begin) + r"\n.*?^" + re.escape(end) + r"\n", "", text)
    scenario = settings.get("quick_scenario")
    if scenario == "all":
        rules = ["MATCH,SELECTOR"]
        dns = []
    elif scenario == "outside-ru":
        rules = [*outside_ru_suffix_rules("DIRECT"), "MATCH,SELECTOR"]
        dns = [*outside_ru_suffix_rules("real-ip"), "MATCH,fake-ip"]
    elif scenario == "blocked":
        # Keep only the preset service providers for matching, then exit directly.
        rules, dns = ["MATCH,DIRECT"], ["MATCH,real-ip"]
        for marker, block, lines in (("  # END SERVICE-ROUTES", RULES, rules),
                                     ("    # END SERVICE-FAKE-IP", DNS, dns)):
            offset = text.index(marker) + len(marker)
            if block == RULES:
                net_end = "  # END NETWORK-PRIORITY"
                if net_end in text:
                    offset = max(offset, text.index(net_end) + len(net_end))
            text = text[:offset] + "\n" + block[0] + "\n" + "".join(block[0].split("#")[0] + "- " + line + "\n" for line in lines) + block[1] + text[offset:]
        return text
    else:
        return text
    text = text.replace("rules:\n", "rules:\n" + RULES[0] + "\n" + "".join("  - " + line + "\n" for line in rules) + RULES[1] + "\n", 1)
    if dns:
        text = text.replace("  fake-ip-filter:\n", "  fake-ip-filter:\n" + DNS[0] + "\n" + "".join("    - " + line + "\n" for line in dns) + DNS[1] + "\n", 1)
    return text
