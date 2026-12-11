"""Find concrete route bindings in applied and staged configuration."""

from functools import lru_cache
import json
from pathlib import Path
from typing import NamedTuple

from provider_priority import _channel_route


ROOT = Path("/etc/mihomo/rules")
FILES = (
    "routing-settings.json", "client-settings.json", "service-routes.json",
    "route-targets.json", "dns-settings.json", "scheduler-tasks.json",
    "geodata/sources.json", "geodata-search-route",
)
TRANSFERABLE = frozenset({"routing-settings.json", "client-settings.json", "service-routes.json",
                          "route-targets.json", "dns-settings.json"})


class RouteReference(NamedTuple):
    filename: str
    path: tuple
    route: str | None
    label: str
    enabled: bool = True
    keeps_profile: bool = True


def _file_stamp(path):
    try:
        stat = path.stat()
    except FileNotFoundError:
        return None
    return stat.st_ino, stat.st_mtime_ns, stat.st_size


def channel_targets(names):
    names = tuple(names)
    return {**{_channel_route(name): name for name in names}, **{name: name for name in names}}


def read_document(path, filename):
    default = [] if filename in {"client-settings.json", "service-routes.json"} else {}
    if filename == "geodata-search-route":
        default = ""
    try:
        raw = path.read_bytes()
    except FileNotFoundError:
        return default
    data = raw.decode("utf-8").strip() if isinstance(default, str) else json.loads(raw)
    if not isinstance(data, type(default)):
        raise ValueError(f"Invalid route configuration: {filename}")
    return data


def _references(filename, data):
    def field(row, key, path, label):
        return RouteReference(filename, (*path, key), row.get(key), label, row.get("enabled", True))

    def dns_rows(servers, path, label):
        for index, row in enumerate(servers):
            yield field(row, "route", (*path, index), f"{label} «{row.get('name') or row.get('address', '')}»")

    def dns_references(values, path, label):
        key = "groups" if values.get("version") == 3 else "servers"
        yield from dns_rows(values.get(key, []), (*path, key), label)

    if filename == "client-settings.json":
        for index, row in enumerate(data):
            yield field(row, "route", (index,), f"Клиент или сеть {row.get('address', '')}")
    elif filename == "service-routes.json":
        for index, row in enumerate(data):
            yield field(row, "target", (index,), f"Правило «{row.get('name', '')}»")
    elif filename == "route-targets.json":
        for net, row in data.items():
            label = f"Маршрут {net}"
            if isinstance(row, str):
                yield RouteReference(filename, (net,), row, label)
            else:
                yield field(row, "target", (net,), label)
    elif filename == "dns-settings.json":
        yield from dns_references(data, (), "DNS")
    elif filename == "routing-settings.json":
        yield field(data, "main_proxy", (), "Основной маршрут")
        for scenario, profile in data.get("scenario_profiles", {}).items():
            path = ("scenario_profiles", scenario)
            label = f"Сценарий «{profile.get('name') or scenario}»"
            yield field(profile, "fallback", path, label)
            yield from dns_references(profile.get("dns", {}), (*path, "dns"), label + " · DNS")
            geodata = profile.get("geodata", {})
            yield field(geodata, "route", (*path, "geodata"), label + " · GeoDAT")
            for source, route in geodata.get("sources", {}).items():
                yield RouteReference(filename, (*path, "geodata", "sources", source), route, label + " · GeoDAT")
    elif filename == "geodata/sources.json":
        for source, row in data.items():
            yield field(row, "route", (source,), f"Источник GeoDAT «{row.get('name') or source}»")
    elif filename == "geodata-search-route":
        yield RouteReference(filename, (), data, "Поисковый индекс GeoDAT")
    elif filename == "scheduler-tasks.json":
        yield from _scheduler_references(filename, data.get("tasks", {}) if data.get("version") == 1 else data)


def _scheduler_references(filename, tasks):
    for task_id, task in tasks.items():
        label = f"Задача планировщика «{task.get('name') or task_id}»"
        enabled = task.get("enabled", False)
        for index, step in enumerate(task.get("steps", []), 1):
            step_label = f"{label} · шаг {index}"
            template = step.get("template")
            inputs = step.get("inputs", {})
            if template in {"channel", "failover_transition"}:
                route = inputs.get("route")
                if route is None and (channel := inputs.get("channel")):
                    route = _channel_route(channel)
                yield RouteReference(filename, (), route, step_label, enabled)
            elif template == "subscription_switch":
                yield RouteReference(filename, (), inputs.get("target_route"), step_label, enabled)
            elif template == "check":
                channels = inputs.get("channels", [inputs.get("channel")])
                for route in (*channels, *inputs.get("routes", [])):
                    yield RouteReference(filename, (), route, step_label, enabled, keeps_profile=False)
            for condition in step.get("conditions", []):
                if reference := condition.get("reference"):
                    yield RouteReference(filename, (), reference.get("channel"), step_label, enabled, keeps_profile=False)


def _concrete(references):
    return (ref for ref in references if isinstance(ref.route, str) and ref.route)


@lru_cache(maxsize=4)
def _configured_references(root, _stamps):
    return tuple(ref for filename in FILES
                 for ref in _concrete(_references(filename, read_document(root / filename, filename))))


def applied_references(root=None):
    root = ROOT if root is None else root
    return _configured_references(root, tuple(_file_stamp(root / filename) for filename in FILES))


def draft_references(root, manifest):
    directory = root / ".configuration-draft"
    files = {name: entry.get("file", name) for name, entry in manifest.get("files", {}).items()}
    for version in (files, manifest.get("scenario_commit", {})):
        for filename, shadow in version.items():
            if filename in FILES:
                yield from _concrete(_references(filename, read_document(directory / shadow, filename)))
    routes = (manifest.get("routes") or {}).get("rows", [])
    clients = (manifest.get("clients") or {}).get("rows", [])
    yield from _concrete(_references("route-targets.json", {row["net"]: row for row in routes}))
    yield from _concrete(_references("client-settings.json", clients))


def pinned_names(names, root=None):
    root = ROOT if root is None else root
    targets = channel_targets(names)
    if not targets:
        return set()
    path = root / ".configuration-draft/manifest.json"
    try:
        manifest = json.loads(path.read_bytes())
    except FileNotFoundError:
        manifest = {}
    return {targets[ref.route] for references in (applied_references(root), draft_references(root, manifest))
            for ref in references if ref.route in targets}


def transfer_route(document, ref, destination):
    row = document
    for key in ref.path[:-1]:
        row = row[key]
    key = ref.path[-1]
    if row[key] != ref.route:
        raise ValueError("Привязки маршрутов изменились. Повторите удаление.")
    row[key] = destination


def required_profiles(db):
    """Keep enabled profiles and profiles directly bound to an applied route."""
    from balancer_conditions import eligible

    profiles = {node["proxy"]["name"]: node for node in db["nodes"] if node.get("provider_profile")}
    overrides = db.get("balance_overrides", {})
    # Match the generated LOADBALANCE membership. Named subscription pools are a
    # subset of it, while a balancer's explicit node member may be disabled there.
    required = {name for name, node in profiles.items() if overrides.get(name, node.get("balance", True))}
    for balancer in db.get("balancers", {}).values():
        for member in balancer.get("members", ()):
            kind, _, name = member.partition(":")
            if kind == "node" and name in profiles and eligible(profiles[name], db, balancer.get("conditions", {})):
                required.add(name)
    if pending := profiles.keys() - required:
        routes = {ref.route for ref in applied_references() if ref.enabled and ref.keeps_profile}
        required.update(name for name in pending if name in routes or _channel_route(name) in routes)
    return required
