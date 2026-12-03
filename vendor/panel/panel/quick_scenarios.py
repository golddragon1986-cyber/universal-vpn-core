"""Routing presets staged by the quick setup wizard."""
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
EXCEPTION_SOURCES = {"outside-ru": OUTSIDE_RU_SOURCES, "whitelist": WHITELIST_SOURCES}
EXCEPTION_TARGET = "TRANSIT"
RULES = ("  # BEGIN QUICK SCENARIO", "  # END QUICK SCENARIO")
SCENARIO_SERVICE_START = "  # BEGIN SCENARIO-SERVICE-RULES\n"
DNS = ("    # BEGIN QUICK SCENARIO DNS", "    # END QUICK SCENARIO DNS")
PROVIDERS = ("  # BEGIN QUICK SCENARIO PROVIDERS", "  # END QUICK SCENARIO PROVIDERS")


def scenario_id(value):
    if value not in PRESETS:
        raise ValueError("Неизвестный сценарий маршрутизации")
    return value


def profile(settings, scenario=None):
    return settings.get("scenario_profiles", {}).get(scenario or settings.get("quick_scenario") or "custom", {})


def fallback_target(settings, scenario):
    if target := profile(settings, scenario).get("fallback"):
        return target
    return "SELECTOR" if scenario in VPN_EXCEPTIONS | {"all"} or (
        scenario == "custom" and settings["main_proxy"] == "TRANSIT") else "DIRECT"


def preset_sources(scenario, sources):
    if scenario == "blocked":
        return {sid for sid, source in sources.items() if source.get("name", "").strip().casefold() in BLOCKED}
    definitions = EXCEPTION_SOURCES.get(scenario, ())
    urls = {row[1] for row in definitions}
    return {sid for sid, source in sources.items() if source.get("url") in urls}


def source_key(scenario, sid, sources):
    url = sources.get(sid, {}).get("url")
    return next(("preset-source:" + name for name, source_url, *_ in EXCEPTION_SOURCES.get(scenario, ())
                 if source_url == url), sid)


def sources_for(scenario, sources, items, settings):
    from service_routes_panel import geo_sources

    geodata = profile(settings, scenario).get("geodata", {})
    refs = {ref["id"] for row in items if scenario_owner(row) == scenario for ref in geo_sources(row)}
    if refs & {"meta:geosite", "meta:geoip"}:
        refs.add("catalog-index")
    excluded = set(geodata.get("excluded", ()))
    eligible = preset_sources(scenario, sources) | refs | set(geodata.get("included", ()))
    return {sid for sid in eligible if (sid in sources or sid == "catalog-index")
            and source_key(scenario, sid, sources) not in excluded}


def pending_exception_rules(scenario, items, sources, settings):
    prepared = {row.get("scenario_rule", row["name"].casefold()) for row in items
                if scenario_owner(row) == scenario and not row.get("scenario_custom")}
    ids = {source.get("url"): sid for sid, source in sources.items() if source.get("url")}
    values = profile(settings, scenario)
    return [
        {"id": "preset:" + name, "name": name, "target": EXCEPTION_TARGET, "enabled": True,
         "quick_scenario": scenario, "scenario_rule": name, "routeros_export": False, "scenario_deferred": True,
         "geo_sources": [{"id": ids.get(url, "preset-source:" + name), "category": category,
                          "file_based": True, "whole_file": category == "*"}]}
        for name, url, _, category in EXCEPTION_SOURCES.get(scenario, ())
        if name not in prepared and name not in values.get("removed_rules", ())
        and "preset-source:" + name not in values.get("geodata", {}).get("excluded", ())
    ]


def scenario_sources(scenario, sources):
    """Include the preset's source definitions before their first registration."""
    known_urls = {source.get("url") for source in sources.values()}
    return {
        **sources,
        **{"preset-source:" + name: {"name": name, "url": url, "behavior": behavior, "route": "SELECTOR",
                                     "kind": "mrs" if url.endswith(".mrs") else "geodat"}
           for name, url, behavior, _ in EXCEPTION_SOURCES.get(scenario, ()) if url not in known_urls},
    }


def source_override(geodata, sid, sources, scenario):
    overrides = geodata.get("sources", {})
    return overrides.get(source_key(scenario, sid, sources)) or overrides.get(sid)


def source_route(sid, sources, settings, scenario):
    geodata = profile(settings, scenario).get("geodata", {})
    inherited = "SELECTOR" if scenario in VPN_EXCEPTIONS and sid in preset_sources(scenario, sources) else None
    return source_override(geodata, sid, sources, scenario) or geodata.get("route") or inherited


def download_route(sid, sources, scenario=None):
    from routing_panel import read_settings
    from service_routes_panel import read_services

    settings = read_settings()
    scoped = scenario is not None
    scenario = scenario or settings.get("quick_scenario") or "custom"
    return (source_route(sid, sources, settings, scenario)
            if scoped or sid in sources_for(scenario, sources, read_services(), settings) else None)


def stage(scenario, report):
    from routing_panel import read_settings, write_settings
    scenario_id(scenario)
    report("Подготовка сценария")
    settings = read_settings()
    if scenario != "custom" and settings["main_proxy"] in {"DIRECT", "TRANSIT", "REJECT"}:
        raise ValueError("Выберите VPN или балансировщик как основной маршрут")
    if scenario == "blocked":
        prepare_blocked(report)
    elif scenario == "outside-ru":
        prepare_outside_ru(report)
        settings["outside_ru_geodata"] = True
    elif scenario == "whitelist":
        from dns_panel import routeros_upstream_dns

        report("Чтение DNS-серверов RouterOS")
        node_dns = routeros_upstream_dns()
        prepare_vpn_sources(WHITELIST_SOURCES, scenario, report, node_dns=node_dns)
        settings["whitelist_node_dns"] = node_dns
    if scenario != "outside-ru":
        settings.pop("outside_ru_geodata", None)
    if scenario != "whitelist":
        settings.pop("whitelist_node_dns", None)
    report("Сохранение сценария в черновик")
    settings["quick_scenario"] = scenario
    write_settings(settings)
    return "Сценарий сохранён в черновик"


def scenario_owner(item):
    if owner := item.get("quick_scenario"):
        return owner
    # Older builds generated the blocked rules without an owner. Manual imports
    # and edits explicitly set routeros_export or dns_answer, respectively.
    name = str(item.get("name", "")).casefold()
    refs = item.get("geo_sources", [])
    if (name in {*BLOCKED, "blocked-from-ru-ip"} and item.get("target") == "SELECTOR"
            and "routeros_export" not in item and "dns_answer" not in item
            and item.get("geo_sets") and len(refs) == 1 and refs[0].get("category") == "*"
            and refs[0].get("whole_file") and refs[0].get("file_based")
            and not item.get("geo_inline") and not item.get("source_repo")
            and not any(item.get(field) for field in (
                "domains", "exact_domains", "keyword_domains", "regex_domains", "networks"))):
        return "blocked"
    return None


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
        sid, _ = matches[0]
        selected.append((name, sid, "*", "SELECTOR", behavior))
    prepare_geo_rules(selected, report, preset="blocked")


def prepare_outside_ru(report):
    prepare_vpn_sources(OUTSIDE_RU_SOURCES, "outside-ru", report)


def prepare_vpn_sources(sources, preset, report, *, node_dns=None):
    import geodata_panel as geo

    selected = []
    for name, url, behavior, category in sources:
        source = next(((sid, item) for sid, item in geo.entries().items() if item.get("url") == url), None)
        if source is None:
            geo.handle({"operation": "register", "name": name, "url": url, "token": geo.TOKEN,
                        "route": "SELECTOR"})
            source = next((sid, item) for sid, item in geo.entries().items() if item.get("url") == url)
        sid, row = source
        if row.get("behavior") not in (None, behavior):
            raise ValueError(f"Источник GeoDAT «{name}» должен иметь тип {behavior}")
        selected.append((name, sid, category, EXCEPTION_TARGET, behavior))
    prepare_geo_rules(selected, report, preset=preset, node_dns=node_dns)


def usable_file(path):
    try:
        return path.is_file() and path.stat().st_size > 0
    except OSError:
        return False


def prepare_geo_rules(selected, report, *, preset, node_dns=None):
    import geodata_panel as geo
    import service_routes_panel as service
    from geodata_service_files import provider_file, remove_providers
    from routing_panel import read_settings

    items = service.read_services()
    owned = {row.get("scenario_rule", row["name"].casefold()): row
             for row in items if scenario_owner(row) == preset and not row.get("scenario_custom")}
    changed = False
    created, obsolete = [], []
    registered = {"preset-source:" + name: sid for name, sid, *_ in selected}
    values = profile(read_settings(), preset)
    removed = values.get("removed_rules", ())
    excluded = set(values.get("geodata", {}).get("excluded", ()))
    try:
        for name, sid, category, target, behavior in selected:
            if name in removed:
                continue
            def step(message):
                report(f"{name} · {message}")
            item = owned.get(name)
            if item is not None and item.get("scenario_deferred"):
                refs = [{**ref, "id": registered.get(ref["id"], ref["id"])} for ref in service.geo_sources(item)]
                service.append_geo_sources(item, refs, step, created, replace=True, node_dns=node_dns)
                item.pop("scenario_deferred")
                item["scenario_geo_configured"] = True
                changed = True
                continue
            if item is not None and item.get("scenario_geo_configured"):
                continue
            if source_key(preset, sid, geo.entries()) in excluded:
                continue
            source = geo.entries()[sid]
            local_file = source.get("file")
            if not local_file or not usable_file(geo.ROOT / local_file):
                step("Скачивание GeoDAT")
                route = download_route(sid, geo.entries(), preset)
                geo.handle({"operation": "refresh", "id": sid, "token": geo.TOKEN}, progress=step,
                           vpn_route=route if route != "DIRECT" else None, scenario=preset, node_dns=node_dns)
                source = geo.entries()[sid]
                local_file = source.get("file")
            if source.get("behavior") != behavior:
                raise ValueError(f"Источник GeoDAT «{name}» должен иметь тип {behavior}")
            reference = {"id": sid, "category": category, "file_based": True,
                         "whole_file": category == "*", "source_file": local_file}
            if item is None:
                item = {"name": name, "target": target, "enabled": True}
                if preset != "blocked":
                    item["routeros_export"] = False
                items.append(item)
            providers = item.get("geo_sets", [])
            sources = item.get("geo_sources", [])
            if (local_file and providers and reference in sources
                    and all(usable_file(provider_file(provider)[0]) for provider in providers)):
                step("Локальные наборы GeoDAT готовы")
                continue
            step("Формирование правила")
            obsolete.extend(providers)
            rules, providers = service.geo_service_rules(sid, category, file_based=True, report=step)
            created.extend(providers)
            reference["file_based"] = bool(providers)
            item.pop("geo_source", None)
            service.merge_geo_inline(item, service.geo_inline_rules(item), rules.get("geo_inline", {}))
            item.update(quick_scenario=preset, scenario_rule=name, geo_sets=providers,
                        geo_count=rules.get("geo_count", 0),
                        geo_sources=[reference])
            extras = [ref for ref in sources if ref.get("user_selected")
                      and (ref["id"], ref["category"]) != (sid, category)]
            if extras:
                service.append_geo_sources(item, extras, step, created)
            changed = True
        if changed:
            report("Сохранение правил в черновик")
            service.write_services(items)
    except Exception:
        remove_providers(created)
        raise
    remove_providers(set(obsolete) - set(created))


def service_rows(items, settings=None, *, scenario=None):
    if settings is None:
        from routing_panel import read_settings
        settings = read_settings()
    selected = scenario or settings.get("quick_scenario")
    if scenario is None and selected == "outside-ru" and not settings.get("outside_ru_geodata"):
        selected = None
    shared, owned = [], []
    for row in items:
        owner = scenario_owner(row)
        if owner is None:
            shared.append(row)
        elif owner == selected and (row.get("scenario_custom") or row.get("scenario_rule", row["name"].casefold()) != "blocked-from-ru-ip"):
            owned.append(row)
    return shared + owned


def outside_ru_suffix_rules(action):
    return [
        f"DOMAIN-SUFFIX,{suffix.encode('idna').decode('ascii')},{action}"
        for suffix in OUTSIDE_RU_TRANSIT_SUFFIXES
    ]


def compose(text, settings):
    for begin, end in (RULES, DNS, PROVIDERS):
        text = re.sub(r"(?ms)^" + re.escape(begin) + r"\n.*?^" + re.escape(end) + r"\n", "", text)
    scenario = settings.get("quick_scenario")
    overrides = profile(settings)
    rules, dns = [], []
    if scenario == "all":
        rules = ["MATCH,SELECTOR"]
        dns = []
    elif scenario == "outside-ru" and not settings.get("outside_ru_geodata"):
        rules = [*outside_ru_suffix_rules("TRANSIT"), "MATCH,SELECTOR"]
        dns = ["MATCH,fake-ip"]
    elif scenario == "blocked" or scenario in VPN_EXCEPTIONS:
        rules, dns = (["MATCH,DIRECT"], ["MATCH,real-ip"]) if scenario == "blocked" else (
            ["MATCH,SELECTOR"], ["MATCH,fake-ip"])
    if target := overrides.get("fallback"):
        rules = [line for line in rules if not line.startswith("MATCH,")] + ["MATCH," + target]
    if "dns" in overrides:
        dns = ["MATCH," + ("fake-ip" if overrides["dns"]["fake_ip"] else "real-ip")]
    for anchors, block, lines, indent in (
        (("  # END SERVICE-ROUTES\n", "  # END NETWORK-PRIORITY\n",
          "  # END SCENARIO-NETWORK-PRIORITY\n"), RULES, rules, "  "),
        (("    # END SERVICE-FAKE-IP\n",), DNS, dns, "    "),
    ):
        if not lines:
            continue
        offset = max(text.index(marker) + len(marker) for marker in anchors if marker in text)
        content = "\n".join([block[0], *(indent + "- " + line for line in lines), block[1]]) + "\n"
        text = text[:offset] + content + text[offset:]
    return text
