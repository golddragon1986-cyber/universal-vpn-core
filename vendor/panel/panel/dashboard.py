"""Short-lived dashboard history shared by all open browsers."""
from collections import Counter, deque
import html
from pathlib import Path
from shutil import disk_usage
import threading
import time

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
    from panel_updater import IMAGE_VERSION_FILE, current_version

    try:
        core = api("/version").get("version")
    except (OSError, ValueError, AttributeError):
        core = None
    panel = current_version(fallback=None)
    if panel is None:
        try:
            panel = IMAGE_VERSION_FILE.read_text(encoding="utf-8").strip() or None
        except (OSError, ValueError):
            pass
    try:
        storage = disk_usage("/etc/mihomo")
    except OSError:
        storage = None
    return {
        "core": core,
        "panel": panel,
        "storage_used": storage.used if storage else None,
        "storage_free": storage.free if storage else None,
    }


def collect_resources():
    global SYSTEM_INFO
    from quick_setup import RESOURCE_FIELDS, read_number
    from router_routes import Router

    while True:
        system = local_system_info()
        point = None
        try:
            resources = Router().call("system/resource")
            if isinstance(resources, list) and len(resources) == 1:
                resources = resources[0]
            cpu, free, total = (read_number(resources.get(RESOURCE_FIELDS[key]))
                                for key in ("load", "memory", "memory_total"))
            point = [time.time(), cpu, max(0, total - free) if free is not None and total else None, total]
            system.update(model=resources.get("board-name"),
                          architecture=resources.get("architecture-name"),
                          firmware=resources.get("version"))
        except (OSError, ValueError, RuntimeError, TypeError, AttributeError):
            pass
        with LOCK:
            SYSTEM_INFO = {**SYSTEM_INFO, **system}
            if point is not None:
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


def snapshot(minutes, requested, *, after=None):
    now = time.time()
    since = now - minutes * 60
    selected = list(dict.fromkeys(requested)) or [""]
    subscriptions = subscription_counters()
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
