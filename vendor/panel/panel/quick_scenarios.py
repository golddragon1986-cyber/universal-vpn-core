"""Routing presets staged by the quick setup wizard."""
import json
import re

BLOCKED = {"blocked-from-ru": "domain", "blocked-for-ru": "domain", "telegram-ip": "ipcidr"}
VPN_EXCEPTIONS = {"outside-ru", "whitelist"}
PRESETS = {"all", "blocked", "custom"} | VPN_EXCEPTIONS
OUTSIDE_RU_TRANSIT_SUFFIXES = (
    "ru", "su", "рф", "рус", "москва", "дети", "онлайн", "сайт", "ком", "орг",
)
OUTSIDE_RU_SOURCES = (
    ("ru-available-only-inside",
     "https://raw.githubusercontent.com/runetfreedom/russia-blocked-geosite/release/geosite-ru-only.dat",
     "domain", "ru-available-only-inside"),
    ("geoip-ru",
     "https://raw.githubusercontent.com/runetfreedom/russia-blocked-geoip/release/mrs/ru.mrs",
     "ipcidr", "*"),
)
WHITELIST_SOURCES = (
    ("ru-whitelist-domain",
     "https://raw.githubusercontent.com/hydraponique/roscomvpn-geosite/release/mihomo/whitelist.mrs",
     "domain", "*"),
    ("ru-whitelist-ip",
     "https://raw.githubusercontent.com/runetfreedom/russia-blocked-geoip/release/mrs/ru-whitelist.mrs",
     "ipcidr", "*"),
)
RULES = ("  # BEGIN QUICK SCENARIO", "  # END QUICK SCENARIO")
DNS = ("    # BEGIN QUICK SCENARIO DNS", "    # END QUICK SCENARIO DNS")
PROVIDERS = ("  # BEGIN QUICK SCENARIO PROVIDERS", "  # END QUICK SCENARIO PROVIDERS")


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
    elif scenario == "outside-ru":
        prepare_outside_ru(report)
        settings["services_enabled"] = True
        settings["outside_ru_geodata"] = True
    elif scenario == "whitelist":
        from dns_panel import routeros_upstream_dns

        report("Чтение DNS-серверов RouterOS")
        node_dns = routeros_upstream_dns()
        prepare_vpn_sources(WHITELIST_SOURCES, scenario, report, node_dns=node_dns)
        settings["services_enabled"] = True
        settings["whitelist_node_dns"] = node_dns
    if scenario != "outside-ru":
        settings.pop("outside_ru_geodata", None)
    if scenario != "whitelist":
        settings.pop("whitelist_node_dns", None)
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

    sources = geo.entries()
    selected = []
    for name, behavior in BLOCKED.items():
        matches = [(sid, row) for sid, row in sources.items() if str(row.get("name", "")).strip().casefold() == name]
        if name == "telegram-ip" and not matches:
            continue
        if len(matches) != 1 or matches[0][1].get("behavior") != behavior:
            raise ValueError(f"Нужен один источник GeoDAT «{name}» типа {behavior}")
        sid, source = matches[0]
        selected.append((name, sid, "*", "SELECTOR", behavior, bool(source.get("url"))))
    prepare_geo_rules(selected, report)


def prepare_outside_ru(report):
    prepare_vpn_sources(OUTSIDE_RU_SOURCES, "outside-ru", report)


def prepare_vpn_sources(sources, preset, report, *, node_dns=None):
    import geodata_panel as geo

    selected = []
    for name, url, behavior, category in sources:
        source = next(((sid, item) for sid, item in geo.entries().items() if item.get("url") == url), None)
        if source is None:
            geo.handle({"operation": "register", "name": name, "url": url, "token": geo.TOKEN,
                        "route": "SELECTOR" if preset == "whitelist" else "DIRECT"})
            source = next((sid, item) for sid, item in geo.entries().items() if item.get("url") == url)
        sid, row = source
        if row.get("behavior") not in (None, behavior):
            raise ValueError(f"Источник GeoDAT «{name}» должен иметь тип {behavior}")
        local_file = row.get("file")
        refresh = preset == "whitelist" or not local_file or not (geo.ROOT / local_file).is_file()
        selected.append((name, sid, category, "TRANSIT", behavior, refresh))
    prepare_geo_rules(selected, report, preset=preset, node_dns=node_dns)
    if preset == "whitelist":
        for _, sid, *_ in selected:
            if geo.entries()[sid].get("route") != "SELECTOR":
                geo.handle({"operation": "set_route", "id": sid, "route": "SELECTOR", "token": geo.TOKEN})


def prepare_geo_rules(selected, report, *, preset=None, node_dns=None):
    import geodata_panel as geo
    import service_routes_panel as service
    from geodata_service_files import remove_providers

    items = service.read_services()
    created, obsolete = [], []
    try:
        for name, sid, category, target, behavior, refresh in selected:
            def step(message):
                report(f"{name} · {message}")
            if refresh:
                step("Скачивание GeoDAT")
                geo.handle({"operation": "refresh", "id": sid, "token": geo.TOKEN}, progress=step,
                           vpn_route="SELECTOR" if preset in VPN_EXCEPTIONS else None, node_dns=node_dns)
                if geo.entries().get(sid, {}).get("behavior") != behavior:
                    raise ValueError(f"Источник GeoDAT «{name}» должен иметь тип {behavior}")
            step("Формирование правила")
            rules, providers = service.geo_service_rules(sid, category, file_based=True, report=step)
            created.extend(providers)
            item = next((row for row in items if row["name"].casefold() == name), None)
            if item is None:
                item = {}
                items.append(item)
            elif preset and item.get("quick_scenario") != preset:
                raise ValueError(f"Имя «{name}» уже занято отдельным правилом")
            obsolete.extend(item.pop("geo_sets", []))
            item.pop("geo_source", None)
            item.pop("geo_inline", None)
            for field in service.GEO_INLINE_FIELDS:
                item[field] = rules.get(field, [])
            item.update(name=name, enabled=True, target=target, geo_sets=providers,
                        geo_count=rules.get("geo_count", 0),
                        geo_sources=[{"id": sid, "category": category, "file_based": bool(providers),
                                      "whole_file": category == "*"}])
            if preset:
                item["quick_scenario"] = preset
                item["routeros_export"] = False
                item.pop("dns_answer", None)
        report("Сохранение правил в черновик")
        service.write_services(items)
    except Exception:
        remove_providers(created)
        raise
    remove_providers(set(obsolete) - set(created))


def service_rows(items, settings=None):
    if settings is None:
        from routing_panel import read_settings
        settings = read_settings()
    scenario = settings.get("quick_scenario")
    if scenario == "blocked":
        return [row for row in items if row["name"].casefold() in BLOCKED]
    if scenario == "whitelist" or (scenario == "outside-ru" and settings.get("outside_ru_geodata")):
        return [row for row in items if row.get("quick_scenario") == scenario]
    if scenario in {"all", "outside-ru"}:
        return []
    return [row for row in items if not row.get("quick_scenario")]


def outside_ru_suffix_rules(action):
    return [
        f"DOMAIN-SUFFIX,{suffix.encode('idna').decode('ascii')},{action}"
        for suffix in OUTSIDE_RU_TRANSIT_SUFFIXES
    ]


def compose(text, settings):
    for begin, end in (RULES, DNS, PROVIDERS):
        text = re.sub(r"(?ms)^" + re.escape(begin) + r"\n.*?^" + re.escape(end) + r"\n", "", text)
    scenario = settings.get("quick_scenario")
    if scenario == "all":
        rules = ["MATCH,SELECTOR"]
        dns = []
    elif scenario == "outside-ru" and not settings.get("outside_ru_geodata"):
        rules = [*outside_ru_suffix_rules("TRANSIT"), "MATCH,SELECTOR"]
        dns = ["MATCH,fake-ip"]
    elif scenario == "blocked" or scenario in VPN_EXCEPTIONS:
        rules, dns = (["MATCH,DIRECT"], ["MATCH,real-ip"]) if scenario == "blocked" else (
            ["MATCH,SELECTOR"], ["MATCH,fake-ip"])
        for marker, block, lines in (("  # END SERVICE-ROUTES", RULES, rules),
                                     ("    # END SERVICE-FAKE-IP", DNS, dns)):
            offset = text.index(marker) + len(marker)
            if block == RULES:
                net_end = "  # END NETWORK-PRIORITY\n"
                if net_end in text:
                    offset = max(offset, text.index(net_end) + len(net_end) - 1)
            text = text[:offset] + "\n" + block[0] + "\n" + "".join(block[0].split("#")[0] + "- " + line + "\n" for line in lines) + block[1] + text[offset:]
        return text
    else:
        return text
    text = text.replace("rules:\n", "rules:\n" + RULES[0] + "\n" + "".join("  - " + line + "\n" for line in rules) + RULES[1] + "\n", 1)
    if dns:
        text = text.replace("  fake-ip-filter:\n", "  fake-ip-filter:\n" + DNS[0] + "\n" + "".join("    - " + line + "\n" for line in dns) + DNS[1] + "\n", 1)
    return text
