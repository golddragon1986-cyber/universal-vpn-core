"""Short-lived dashboard history shared by all open browsers."""
from collections import Counter, deque
import html
from pathlib import Path
import re
from shutil import disk_usage
from subprocess import SubprocessError
import threading
import time
from urllib.parse import quote

from ui_i18n import text
from panel_events import CHANGES


LOCK = threading.Lock()
TRAFFIC = deque(maxlen=121)
RESOURCES = deque(maxlen=241)
PREVIOUS = None
CONNECTIONS = None
CHANNELS = ()
SYSTEM_INFO = {}
PERIOD = 15
CGROUP_MEMORY = Path("/sys/fs/cgroup")


def observe_connections(payload, totals):
    global PREVIOUS, CONNECTIONS, CHANNELS
    connections = payload.get("connections") or []
    counts = Counter(connection.get("metadata", {}).get("network") for connection in connections)
    counters = {
        "": (int(payload["downloadTotal"]), int(payload["uploadTotal"])),
        **{name: (value["download"], value["upload"]) for name, value in totals.items()},
    }
    now, monotonic = time.time(), time.monotonic()
    with LOCK:
        CONNECTIONS = [now, len(connections), counts["tcp"], counts["udp"]]
        CHANNELS = tuple(totals)
        if PREVIOUS is not None:
            previous_time, before = PREVIOUS
            elapsed = monotonic - previous_time
            if 0 < elapsed <= 90 and all(new >= old for new, old in zip(counters[""], before[""])):
                rates = {}
                for name, current in counters.items():
                    incoming, outgoing = (round(max(0, new - old) * 8 / elapsed / 1e6, 2)
                                          for new, old in zip(current, before.get(name, (0, 0))))
                    if not name or incoming or outgoing:
                        rates[name] = (incoming, outgoing)
                TRAFFIC.append((now, rates))
        PREVIOUS = (monotonic, counters)
    CHANGES.publish("dashboard")


def local_system_info():
    from boot_config import api
    from component_versions import REPOS
    from panel_updater import IMAGE_VERSION_FILE, REPOSITORY, installed_release

    try:
        core = api("/version").get("version")
    except (OSError, ValueError, AttributeError):
        core = None
    release = installed_release()
    panel = release.get("version")
    panel_tag = release.get("tag")
    if not panel:
        try:
            panel = IMAGE_VERSION_FILE.read_text(encoding="utf-8").strip() or None
        except (OSError, ValueError):
            pass
        if panel and re.fullmatch(r"\d+\.\d+[a-z]?(?:\.\d{6}\.\d{4})?", panel):
            panel_tag = "v" + panel
    try:
        storage_free = disk_usage("/etc/mihomo").free
    except OSError:
        storage_free = None
    return {
        "core": core,
        "core_url": ("https://github.com/" + REPOS["mihomo"] + "/releases/tag/" + core
                     if isinstance(core, str) and re.fullmatch(r"v\d+\.\d+\.\d+", core) else None),
        "panel": panel,
        "panel_url": ("https://github.com/" + REPOSITORY + "/releases/tag/" + quote(panel_tag, safe="")
                      if isinstance(panel_tag, str) and panel_tag else None),
        "storage_free": storage_free,
    }


def container_memory():
    def read_bytes(name):
        try:
            value = (CGROUP_MEMORY / name).read_text(encoding="ascii").strip()
            return int(value) if value.isdecimal() else None
        except (OSError, ValueError):
            return None

    return read_bytes("memory.current"), read_bytes("memory.max") or None


def collect_resources():
    global SYSTEM_INFO
    from quick_setup import RESOURCE_FIELDS, read_number
    from router_routes import Router
    from vpn_components import used_bytes

    size_due = 0
    while True:
        system = local_system_info()
        now = time.monotonic()
        if now >= size_due:
            size_due = now + 300
            try:
                system["container_size"] = used_bytes(timeout=3)
            except (OSError, RuntimeError, SubprocessError, ValueError):
                pass
        cpu = used = total = None
        try:
            resources = Router().call("system/resource")
            if isinstance(resources, list) and len(resources) == 1:
                resources = resources[0]
            cpu, free, total = (read_number(resources.get(RESOURCE_FIELDS[key]))
                                for key in ("load", "memory", "memory_total"))
            used = max(0, total - free) if free is not None and total else None
            system.update(model=resources.get("board-name"),
                          architecture=resources.get("architecture-name"),
                          firmware=resources.get("version"))
        except (OSError, ValueError, RuntimeError, TypeError, AttributeError):
            pass
        container_used, container_limit = container_memory()
        point = [time.time(), cpu, used, total, container_used, container_limit]
        with LOCK:
            SYSTEM_INFO = {**SYSTEM_INFO, **system}
            if any(value is not None for value in (cpu, used, container_used)):
                RESOURCES.append(point)
        CHANGES.publish("dashboard")
        time.sleep(PERIOD)


def start():
    threading.Thread(target=collect_resources, name="dashboard-resources", daemon=True).start()


def subscription_counters():
    from proxy_manager import read

    try:
        subscriptions = read().get("subscriptions") or {}
    except (OSError, ValueError):
        return None
    rows = []
    for sub in subscriptions.values():
        usage = sub.get("usage")
        if not isinstance(usage, dict):
            usage = {}
        upload, download, total = (usage.get(field) for field in ("upload", "download", "total"))
        expires = usage.get("expire")
        used = upload + download if isinstance(upload, int) and isinstance(download, int) else None
        remaining = max(0, total - used) if isinstance(total, int) and total > 0 and used is not None else None
        rows.append({"name": sub["name"], "used": used, "remaining": remaining,
                     "unlimited": total == 0, "expires": expires if isinstance(expires, int) else None})
    return rows


def routing_status():
    from configuration_draft import applied, preview
    from provider_priority import primary_scenario
    from proxy_manager import read as read_proxies
    from quick_failover import FAILOVER_CHOICE_PREFIX, configured_scenario_pairs
    from routing_panel import read_settings

    try:
        with preview():
            selected = read_settings(current="")
            with applied():
                active = read_settings(current="")
            profiles = selected.get("scenario_profiles", {})
            groups = {
                member: FAILOVER_CHOICE_PREFIX + pair.task_id
                for pair in configured_scenario_pairs()
                if pair.owned and pair.primary in profiles and pair.reserve in profiles
                for member in (pair.primary, pair.reserve)
            }
            db = read_proxies() if any(settings["main_proxy"].startswith("CHANNEL-") for settings in (active, selected)) else {}
            active_scenario = primary_scenario(active, db)
            selected_scenario = primary_scenario(selected, db)
    except (OSError, ValueError, RuntimeError):
        return None

    scenario = {"active": groups.get(active_scenario, active_scenario),
                "selected": groups.get(selected_scenario, selected_scenario)}
    normal = selected.get("quick_scenario") or "custom"
    if selected_scenario != normal:
        scenario["normal"] = groups.get(normal, normal)
    return {
        "route": {"active": active["main_proxy"], "selected": selected["main_proxy"]},
        "scenario": scenario,
    }


def snapshot(minutes, requested, *, after=None):
    now = time.time()
    since = now - minutes * 60
    selected = list(dict.fromkeys(requested)) or [""]
    subscriptions = subscription_counters()
    routing = routing_status()
    after = after or {}
    with LOCK:
        points = [(stamp, [rates.get(name, (0, 0)) for name in selected])
                  for stamp, rates in TRAFFIC if stamp >= since and stamp > after.get("traffic", 0)]
        return {
            "now": now,
            "series": selected,
            "traffic": points,
            "resources": [point for point in RESOURCES if point[0] >= since and point[0] > after.get("resources", 0)],
            "connections": CONNECTIONS[1:] if CONNECTIONS and now - CONNECTIONS[0] <= 90 else None,
            "channels": sorted(CHANNELS),
            "subscriptions": subscriptions,
            "routing": routing,
            "system": SYSTEM_INFO,
        }


def render(channels):
    from scenario_panel import render_picker

    template = text(Path(__file__).with_suffix(".html").read_text(encoding="utf-8"))
    script = text(Path(__file__).with_suffix(".js").read_text(encoding="utf-8"))
    channel_options = "".join(f'<option>{html.escape(name)}</option>' for name in sorted(set(channels)))
    return (template.replace("<!--SCENARIO_PICKER-->", render_picker())
            .replace("<!--CHANNELS-->", channel_options)
            .replace("<!--DASHBOARD_SCRIPT-->", "<script>" + script + "</script>"))
