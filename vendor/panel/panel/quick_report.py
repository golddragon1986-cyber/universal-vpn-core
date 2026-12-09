"""Summarize a configuration draft without changing RouterOS."""
import ipaddress

import router_routes as rr
from service_network_policy import ROUTEROS_RULE_LIMIT

BLOCK_ROUTES = 10000


def service_destinations(*, include_container=False):
    from routes_table_ui import service_networks
    from transit_mode import capture_mode
    from service_network_policy import draft_rules, export_selected

    capture = None if include_container else capture_mode(check_networks=False)
    return {str(network) for row in draft_rules()
            if row.get("enabled", True) and row.get("target") != "PASS"
            and (include_container or export_selected(row, capture))
            for value in service_networks(row)
            if (network := ipaddress.ip_network(value, strict=False)).version == 4}


def route_plan(router, routes, current, desired, *, include_draft_count=False, compiled=None):
    existing = {row["net"]: row for row in current if not row.get("override")}
    manual = {row["net"]: row for row in desired if not row.get("override") and row.get("target") != "DIRECT"}
    service = service_destinations() if compiled is None else rr.service_networks(compiled)
    service.update(row["net"] for row in desired if row.get("override") and row.get("enabled", True)
                   and row.get("target") != "DIRECT")
    main = {row["dst-address"] for row in routes if row.get("routing-table", "main") == "main"
            and row.get("comment") != rr.SERVICE_ROUTE and not rr.mutable(row)}
    addresses, servers = router.addresses(), rr.server_ips()
    eligible = set()
    for net in service - manual.keys() - main:
        try:
            eligible.add(rr.validate_destination(net, addresses, servers))
        except rr.ProtectedServiceDestination:
            pass
    old_service = {row["dst-address"] for row in routes if row.get("comment") == rr.SERVICE_ROUTE and rr.via_container(row)}
    planned = len(manual) + len(eligible)
    if compiled is not None:
        planned += len(rr.direct_networks(compiled))
    added = len((manual.keys() | eligible) - (existing.keys() | old_service))
    removed = len((existing.keys() | old_service) - (manual.keys() | eligible))
    updated = sum(any(existing[net].get(key) != manual[net].get(key) for key in ("label", "metric", "enabled"))
                  for net in existing.keys() & manual.keys())
    updated += len((manual.keys() & old_service) | (existing.keys() & eligible))
    pending = added + removed + updated
    load = max(planned, pending)
    over_capacity = compiled is not None and planned > ROUTEROS_RULE_LIMIT
    result = dict(planned=planned, pending=pending, added=added, removed=removed, updated=updated,
                  warning=load > ROUTEROS_RULE_LIMIT, blocked=over_capacity or load >= BLOCK_ROUTES)
    if include_draft_count:
        result["draft"] = len({row["net"] for row in desired} | service_destinations(include_container=True))
    return result


def require_safe_routes(planned, pending):
    if max(planned, pending) >= BLOCK_ROUTES:
        raise ValueError(f"Применение остановлено: {planned} маршрутов, {pending} изменений RouterOS. Порог — {BLOCK_ROUTES}.")


def require_route_capacity(planned):
    if planned > ROUTEROS_RULE_LIMIT:
        raise ValueError(f"В RouterOS запланировано {planned} записей маршрутов. Лимит — {ROUTEROS_RULE_LIMIT}.")


def dns_report(router, settings, items):
    from configuration_draft import state_path
    from dns_panel import real_ip_default, tunnel_mode
    from quick_scenarios import OUTSIDE_RU_TRANSIT_SUFFIXES, VPN_EXCEPTIONS, runtime_scenario, scenario_kind, service_rows
    from routing_panel import resolve_target
    from service_network_policy import dns_answer
    from service_routes_panel import service_domains_for_listing

    selected = runtime_scenario(settings)
    scenario = scenario_kind(settings, selected) if selected is not None else None
    records = set()
    pattern_count = 0
    fake = not tunnel_mode()
    real_default = real_ip_default()
    if fake and scenario not in VPN_EXCEPTIONS | {"all"}:
        for item in service_rows(items, settings) if settings["services_enabled"] else []:
            if not item.get("enabled", True) or item.get("port_matches") or item["target"] == "PASS":
                continue
            if dns_answer(item, resolve_target(item["target"]), real_ip_default=real_default) != "fake-ip":
                continue
            records.update(domain for domain in service_domains_for_listing(item) if domain)
            pattern_count += len(item.get("keyword_domains", [])) + len(item.get("regex_domains", []))
    if fake and not real_default and scenario not in VPN_EXCEPTIONS | {"blocked"} and resolve_target() not in {"DIRECT", "REJECT"}:
        root = rr.ROOT / "rules"
        # These are finite inputs to the legacy domain provider, independent of the live cache.
        def names(file):
            path = state_path(root / ("ru-blocked-" + file + ".txt"))
            if path.is_file():
                with path.open(encoding="utf-8") as stream:
                    return {line.strip() for line in stream if line.strip() and not line.startswith("#")}
            return set()
        records.update((names("source") | names("local-add")) - names("local-remove") - names("local-delete"))
    try:
        cache = router.call("ip/dns")
        if isinstance(cache, list):
            cache = cache[0] if cache else {}
        dns_cache = {key: cache.get(key) for key in ("cache-size", "cache-used")}
    except (OSError, ValueError, RuntimeError, TypeError, AttributeError):
        dns_cache = {}
    direct_sets = []
    if scenario in VPN_EXCEPTIONS:
        if scenario == "whitelist" or settings.get("outside_ru_geodata"):
            direct_sets = [row["name"] for row in service_rows(items, settings) if
                           settings["services_enabled"] and row.get("enabled", True) and not row.get("port_matches")
                           and row["target"] in {"DIRECT", "TRANSIT"}]
        else:
            direct_sets = ["." + suffix for suffix in OUTSIDE_RU_TRANSIT_SUFFIXES]
    return dict(mode="fake-ip" if fake else "real-ip",
                fake_entries=None if scenario in VPN_EXCEPTIONS else len(records),
                patterns=pattern_count, real_suffixes=[], direct_sets=direct_sets,
                vpn_server_dns=settings.get("whitelist_node_dns", {}).get("servers", []) if scenario == "whitelist" else [],
                router_cache=dns_cache)


def add_capture_to_report(plan, routes, manifest):
    from client_policy import TABLE, TAG, effective, read as read_clients
    from transit_mode import active, active_port_matches

    clients = (manifest.get("clients") or {}).get("rows")
    capture = active() or bool(active_port_matches()) or any(
        row.get("route", "RULES") not in {"RULES", "BYPASS"}
        for _, row in effective(read_clients() if clients is None else clients)
    )
    existing = [row for row in routes if row.get("routing-table") == TABLE
                and row.get("comment") == TAG and row.get("dst-address") == "0.0.0.0/0"]
    plan["capture"] = capture
    plan["draft"] += int(capture)
    plan["planned"] += int(capture)
    if capture and not existing:
        plan["added"] += 1
    elif capture and not any(
        row.get("gateway") in {"172.31.41.2@main", "172.31.41.2"} and not rr.yes(row.get("disabled"))
        for row in existing
    ):
        plan["updated"] += 1
    plan["removed"] += max(0, len(existing) - int(capture))
    plan["pending"] = plan["added"] + plan["removed"] + plan["updated"]
    load = max(plan["planned"], plan["pending"])
    plan["warning"] = load > ROUTEROS_RULE_LIMIT
    plan["blocked"] = load >= BLOCK_ROUTES


def profile_rule_summary(node):
    from routes_table_ui import network_conditions
    from service_rule_conditions import parse
    from vpn_profile_runtime import _GEO_IP, _cached_geo_asset, _provider_geo_path, _saved_geo_revision
    from vpn_profile_runtime import profile_model, profile_rules
    from vpn_provider_scenario import split_rule

    model = profile_model(node) or {}
    count = 0
    uses_geoip = False
    for rule in profile_rules(model):
        match, _ = split_rule(rule)
        if match == "MATCH":
            break
        count += 1
        if not uses_geoip and "GEOIP," in match.upper():
            try:
                uses_geoip = any(leaf["kind"] == "GEOIP" for leaf in network_conditions(parse(match, limit=None)))
            except ValueError:
                continue

    if not uses_geoip:
        return count, False
    source = (model.get("geo_sources") or {}).get(_GEO_IP)
    if source is None:
        return count, _cached_geo_asset(_GEO_IP)[0] is None
    if not isinstance(source, dict) or not source.get("url"):
        return count, True

    path = _provider_geo_path(source, _GEO_IP)
    try:
        available = path.is_file() and path.stat().st_size and _saved_geo_revision(path) >= int(source.get("revision") or 0)
    except (OSError, ValueError):
        available = False
    return count, not available


def report(client):
    from configuration_draft import load, preview
    from provider_priority import active_profile, scenario_id
    from route_batch import snapshot
    from routing_panel import main_route_choices, read_settings
    from quick_scenarios import USER_SCENARIO
    from scenario_panel import scenario_name
    from service_routes_panel import read_services
    from vpn_provider_scenario import scenario_name as provider_name

    with preview():
        router = rr.Router()
        routes = router.routes()
        current = snapshot(routes)
        manifest = load()
        desired = (manifest.get("routes") or {}).get("rows", current)
        settings = read_settings()
        if node := active_profile(settings):
            selected, name = scenario_id(node), provider_name(node)
            scenario_rules, geoip_pending = profile_rule_summary(node)
        else:
            selected = settings.get("quick_scenario", "custom")
            name = scenario_name(settings, selected) if USER_SCENARIO.fullmatch(selected) else None
            scenario_rules, geoip_pending = None, False
        plan = route_plan(router, routes, current, desired, include_draft_count=True)
        add_capture_to_report(plan, routes, manifest)
        main_route = settings["main_proxy"]
        return dict(client=client, scenario=selected, scenario_name=name,
                    scenario_rules=scenario_rules, geoip_pending=geoip_pending,
                    main_route=main_route, main_route_name=dict(main_route_choices([main_route]))[main_route],
                    revision=manifest["revision"],
                    routes=plan, dns=dns_report(router, settings, read_services()))
