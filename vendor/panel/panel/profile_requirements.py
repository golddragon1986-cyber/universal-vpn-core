"""Determine which saved subscription profiles need a persistent local core."""

from functools import lru_cache
import json
from pathlib import Path

from provider_priority import channel_route


ROOT = Path("/etc/mihomo/rules")
FILES = (
    "routing-settings.json", "client-settings.json", "service-routes.json",
    "route-targets.json", "dns-settings.json", "scheduler-tasks.json",
    "geodata/sources.json", "geodata-search-route",
)


def _file_stamp(path):
    try:
        stat = path.stat()
    except FileNotFoundError:
        return None
    return stat.st_ino, stat.st_mtime_ns, stat.st_size


def _enabled_routes(rows, field):
    return {row.get(field) for row in rows if row.get("enabled", True)}


@lru_cache(maxsize=4)
def _configured_routes(root, _stamps):
    def load(name, default):
        try:
            data = json.loads((root / name).read_bytes())
        except FileNotFoundError:
            return default
        if not isinstance(data, type(default)):
            raise ValueError(f"Invalid route configuration: {name}")
        return data

    routing = load("routing-settings.json", {})
    routes = {routing.get("main_proxy")}
    routes.update(_enabled_routes(load("client-settings.json", []), "route"))
    routes.update(_enabled_routes(load("service-routes.json", []), "target"))
    saved_routes = load("route-targets.json", {}).values()
    routes.update(_enabled_routes(
        ({"target": value} if isinstance(value, str) else value for value in saved_routes), "target",
    ))
    routes.update(_enabled_routes(load("dns-settings.json", {}).get("servers", []), "route"))
    for profile in routing.get("scenario_profiles", {}).values():
        routes.add(profile.get("fallback"))
        routes.update(_enabled_routes(profile.get("dns", {}).get("servers", []), "route"))
        geodata = profile.get("geodata", {})
        routes.add(geodata.get("route"))
        routes.update(geodata.get("sources", {}).values())
    routes.update(_enabled_routes(load("geodata/sources.json", {}).values(), "route"))
    try:
        routes.add((root / "geodata-search-route").read_text(encoding="utf-8").strip())
    except FileNotFoundError:
        pass

    tasks = load("scheduler-tasks.json", {})
    if tasks.get("version") == 1:
        tasks = tasks.get("tasks", {})
    for task in tasks.values():
        if not task.get("enabled", False):
            continue
        for step in task.get("steps", []):
            template = step.get("template")
            inputs = step.get("inputs", {})
            if template in {"channel", "failover_transition"}:
                routes.add(inputs.get("route", inputs.get("channel")))
            elif template == "subscription_switch":
                routes.add(inputs.get("target_route"))
    return frozenset(route for route in routes if route)


def required_profiles(db):
    """Keep enabled profiles and profiles directly bound to an applied route."""
    profiles = {node["proxy"]["name"]: node for node in db["nodes"] if node.get("provider_profile")}
    overrides = db.get("balance_overrides", {})
    # Match the generated LOADBALANCE membership. Named subscription pools are a
    # subset of it, while a balancer's explicit node member may be disabled there.
    required = {name for name, node in profiles.items() if overrides.get(name, node.get("balance", True))}
    for balancer in db.get("balancers", {}).values():
        for member in balancer.get("members", ()):
            kind, _, name = member.partition(":")
            if kind == "node" and name in profiles and not profiles[name].get("stale"):
                required.add(name)
    if pending := profiles.keys() - required:
        routes = _configured_routes(ROOT, tuple(_file_stamp(ROOT / name) for name in FILES))
        required.update(name for name in pending if name in routes or channel_route(profiles[name]) in routes)
    return required
