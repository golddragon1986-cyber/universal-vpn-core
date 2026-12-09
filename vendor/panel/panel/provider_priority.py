"""Apply the explicitly selected subscription scenario to main routing."""

import json
import re


BEGIN = "  # BEGIN SUBSCRIPTION PROFILE RULES"
END = "  # END SUBSCRIPTION PROFILE RULES"
FALLBACK_BEGIN = "  # BEGIN SUBSCRIPTION PROFILE FALLBACK"
FALLBACK_END = "  # END SUBSCRIPTION PROFILE FALLBACK"
PROXIES_BEGIN = "# BEGIN SUBSCRIPTION PROFILE PROXIES"
PROXIES_END = "# END SUBSCRIPTION PROFILE PROXIES"
PROVIDERS_BEGIN = "  # BEGIN SUBSCRIPTION GEOSITE PROVIDERS"
PROVIDERS_END = "  # END SUBSCRIPTION GEOSITE PROVIDERS"
SAVED_MATCH = "  # SUBSCRIPTION PROFILE ORIGINAL MATCH "
SAVED_OPTION = "# SUBSCRIPTION PROFILE ORIGINAL OPTION "
OPTION = " # SUBSCRIPTION PROFILE OPTION"
CLIENT_END = "  # END CLIENT-POLICY\n"
MANUAL_RULE_ENDS = (CLIENT_END, "  # END NETWORK-PRIORITY\n", "  # END SERVICE-ROUTES\n")
RULES = re.compile(r"(?m)^rules:[ \t]*\n(?P<body>(?:[ \t]+[^\n]*\n|\n)*)")
MATCH = re.compile(r"^\s*-\s*[\"']?MATCH,", re.IGNORECASE)
SCENARIO_PREFIX = "subscription:"


def _channel_route(name):
    name = re.sub(r"[^A-Za-z0-9_-]+", "-", name).strip("-")
    return "CHANNEL-" + name


def channel_route(node):
    return _channel_route(node["proxy"]["name"])


def scenario_id(node):
    return SCENARIO_PREFIX + node["proxy"]["name"]


def selected_subscription(settings):
    key = settings.get("subscription_scenario")
    if isinstance(key, str) and key.startswith(SCENARIO_PREFIX):
        name = key.removeprefix(SCENARIO_PREFIX)
        if name and _channel_route(name) == settings.get("main_proxy"):
            return key
    return None


def profile_for_route(route, db=None, *, scenario=None):
    if not isinstance(route, str) or not route.startswith("CHANNEL-"):
        return None
    if db is None:
        from proxy_manager import read
        db = read()
    return next((node for node in db.get("nodes", ()) if node.get("provider_profile")
                 and channel_route(node) == route and (scenario is None or scenario_id(node) == scenario)), None)


def active_profile(settings=None, db=None):
    if settings is None:
        from routing_panel import read_settings
        settings = read_settings()
    if key := selected_subscription(settings):
        return profile_for_route(settings["main_proxy"], db, scenario=key)
    return None


def primary_scenario(settings, db=None):
    """Report the chosen subscription scenario or the saved ordinary scenario."""
    node = active_profile(settings, db)
    return scenario_id(node) if node else settings.get("quick_scenario") or "custom"


def priority_rules(node, main_proxy):
    from vpn_profile_runtime import priority_proxy, profile_model, profile_rules

    rules, proxies = [], {}
    fallback = "MATCH," + main_proxy
    for rule in profile_rules(profile_model(node)):
        match, target = rule.removesuffix(",no-resolve").rsplit(",", 1)
        if target == "DIRECT":
            target = "TRANSIT"
        elif target != "REJECT":
            if target not in proxies:
                proxies[target] = priority_proxy(node, target)
            target = proxies[target]["name"]
        if match == "MATCH":
            fallback = f"MATCH,{target}"
            break
        suffix = ",no-resolve" if rule.endswith(",no-resolve") else ""
        rules.append(f"{match},{target}{suffix}")
    return rules, list(proxies.values()), fallback


def strip(text):
    for start, end in ((BEGIN, END), (FALLBACK_BEGIN, FALLBACK_END), (PROXIES_BEGIN, PROXIES_END),
                       (PROVIDERS_BEGIN, PROVIDERS_END)):
        pattern = rf"(?ms)^{re.escape(start)}\n.*?^{re.escape(end)}\n"
        text = re.sub(pattern, "", text)
    text = re.sub(rf"(?m)^[^\n]*{re.escape(OPTION)}\n", "", text)
    return re.sub(rf"(?m)^(?:{re.escape(SAVED_MATCH)}|{re.escape(SAVED_OPTION)})", "", text)


def _insert_proxies(text, proxies):
    if not proxies:
        return text
    lines = "".join("  - " + json.dumps(proxy, ensure_ascii=False) + "\n" for proxy in proxies)
    section = re.search(r"(?m)^proxies:[ \t]*(?:#.*)?\n", text)
    if not section:
        empty = re.search(r"(?m)^proxies:[ \t]*\[\][ \t]*(?:#.*)?\n", text)
        if empty:
            text = text[:empty.start()] + SAVED_OPTION + empty[0] + text[empty.end():]
        elif re.search(r"(?m)^proxies:", text):
            raise ValueError("Не удалось добавить выходы профиля в раздел прокси Mihomo.")
        return PROXIES_BEGIN + "\nproxies:\n" + lines + PROXIES_END + "\n" + text
    block = PROXIES_BEGIN + "\n" + lines + PROXIES_END + "\n"
    return text[:section.end()] + block + text[section.end():]


def _insert_rule_providers(text, providers):
    if not providers:
        return text
    lines = "".join(f"  {json.dumps(name)}: {json.dumps(provider)}\n" for name, provider in providers.items())
    block = PROVIDERS_BEGIN + "\n" + lines + PROVIDERS_END + "\n"
    section = re.search(r"(?m)^rule-providers:[ \t]*(?:#.*)?\n", text)
    if not section:
        raise ValueError("Не найден раздел провайдеров правил Mihomo.")
    return text[:section.end()] + block + text[section.end():]


def _set_option(text, name, indent="", start=0, end=None):
    end = len(text) if end is None else end
    section = text[start:end]
    match = re.search(rf"(?m)^{indent}{re.escape(name)}:[^\n]*\n", section)
    line = f"{indent}{name}: true{OPTION}\n"
    if match:
        if re.fullmatch(r"\s*true(?:\s*#.*)?\s*", match[0].partition(":")[2], re.IGNORECASE):
            return text
        section = section[:match.start()] + SAVED_OPTION + match[0] + line + section[match.end():]
    else:
        section = line + section
    return text[:start] + section + text[end:]


def _with_bittorrent(text):
    section = re.search(r"(?m)^sniffer:[ \t]*(?:#.*)?\n", text)
    if not section:
        empty = re.search(r"(?m)^sniffer:[ \t]*\{\}[ \t]*(?:#.*)?\n", text)
        if empty:
            text = text[:empty.start()] + SAVED_OPTION + empty[0] + text[empty.end():]
        elif re.search(r"(?m)^sniffer:", text):
            raise ValueError("Не удалось включить распознавание BitTorrent в конфигурации Mihomo.")
        return text.rstrip("\n") + f"\nsniffer:{OPTION}\n  bittorrent: true{OPTION}\n"
    end = re.search(r"(?m)^[^#\s]", text[section.end():])
    return _set_option(text, "bittorrent", "  ", section.end(), section.end() + end.start() if end else None)


def _with_geodata(text, rules, *, home=None):
    from vpn_profile_runtime import ROOT, _GEO_IP, _geo_asset, _geo_assets

    if home is None:
        home = ROOT.parent
    assets = _geo_assets({"rules": rules})
    for filename in assets:
        source = _geo_asset(filename)
        if source.parent == home:
            continue
        target = home / filename
        if not target.is_file():
            try:
                target.symlink_to(source.resolve())
            except FileExistsError:
                if not target.is_file():
                    raise ValueError(f"Файл GeoDAT профиля недоступен: {filename}") from None
    return _set_option(text, "geodata-mode") if _GEO_IP in assets else text


def with_rule_features(text, rules, *, home=None):
    if any(rule.startswith("PROTOCOL,bittorrent,") for rule in rules):
        text = _with_bittorrent(text)
    return _with_geodata(text, rules, home=home)


def compose(text, settings, *, native_rules=()):
    text = strip(text)
    if not (node := active_profile(settings)):
        return with_rule_features(text, native_rules)

    from vpn_profile_runtime import compile_geosite, compile_provider_geoip, profile_model

    rules, proxies, fallback = priority_rules(node, settings["main_proxy"])
    sources = profile_model(node).get("geo_sources")
    rules, _, _, providers = compile_geosite(rules, geo_sources=sources) if sources else compile_geosite(rules)
    rules, ip_providers = compile_provider_geoip(rules, sources)
    section = RULES.search(text)
    if section is None:
        raise ValueError("В конфигурации отсутствует раздел правил Mihomo.")
    body = section["body"]
    body = "".join(SAVED_MATCH + line if MATCH.match(line) else line for line in body.splitlines(keepends=True))
    if rules:
        position = max((body.index(marker) + len(marker) for marker in MANUAL_RULE_ENDS if marker in body), default=0)
        block = "\n".join([BEGIN, *("  - " + json.dumps(rule, ensure_ascii=False) for rule in rules), END]) + "\n"
        body = body[:position] + block + body[position:]
    body = body.rstrip("\n") + "\n" if body else ""
    body += FALLBACK_BEGIN + "\n  - " + json.dumps(fallback, ensure_ascii=False) + "\n" + FALLBACK_END + "\n"
    text = text[:section.start("body")] + body + text[section.end("body"):]
    text = _insert_rule_providers(_insert_proxies(text, proxies), {**providers, **ip_providers})
    return with_rule_features(text, [*native_rules, *rules])
