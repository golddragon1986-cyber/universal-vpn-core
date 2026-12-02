"""Short-lived dashboard history shared by all open browsers."""
from collections import Counter, deque
import html
import json
from pathlib import Path
import threading
import time

from ui_i18n import text


LOCK = threading.Lock()
TRAFFIC = deque(maxlen=121)
RESOURCES = deque(maxlen=241)
PREVIOUS = None
CONNECTIONS = None
CHANNELS = ()
PERIOD = 15
SCENARIOS = (
    ("all", "Всё через VPN"),
    ("blocked", "Всё что заблокировано через VPN"),
    ("outside-ru", "Всё кроме России через VPN"),
    ("whitelist", "Работа в Белые списки"),
    ("custom", "Ручная настройка"),
)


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


def collect_resources():
    from quick_setup import RESOURCE_FIELDS, read_number
    from router_routes import Router

    while True:
        try:
            resources = Router().call("system/resource")
            if isinstance(resources, list) and len(resources) == 1:
                resources = resources[0]
            cpu, free, total = (read_number(resources.get(RESOURCE_FIELDS[key]))
                                for key in ("load", "memory", "memory_total"))
            with LOCK:
                RESOURCES.append([time.time(), cpu, max(0, total - free) if free is not None and total else None, total])
        except (OSError, ValueError, RuntimeError, TypeError, AttributeError):
            pass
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


def snapshot(minutes, requested):
    now = time.time()
    since = now - minutes * 60
    selected = list(dict.fromkeys(requested)) or [""]
    subscriptions = subscription_counters()
    with LOCK:
        points = [(stamp, [rates.get(name, (0, 0)) for name in selected])
                  for stamp, rates in TRAFFIC if stamp >= since]
        return {
            "now": now,
            "series": selected,
            "traffic": points,
            "resources": [point for point in RESOURCES if point[0] >= since],
            "connections": CONNECTIONS[1:] if CONNECTIONS and now - CONNECTIONS[0] <= 90 else None,
            "channels": sorted(CHANNELS),
            "subscriptions": subscriptions,
        }


def render(channels):
    from configuration_draft import active_bytes
    from routing_panel import read_settings

    active = json.loads(active_bytes("routing-settings.json") or b"{}").get("quick_scenario") or "custom"
    selected = read_settings().get("quick_scenario") or "custom"
    options = []
    for value, label in SCENARIOS:
        attributes = (' selected' if value == selected else '') + (' class="current-route"' if value == active else '')
        options.append(f'<option value="{value}"{attributes}>{html.escape(text(label))}</option>')
    template = text(Path(__file__).with_suffix(".html").read_text(encoding="utf-8"))
    script = text(Path(__file__).with_suffix(".js").read_text(encoding="utf-8"))
    channel_options = "".join(f'<option>{html.escape(name)}</option>' for name in sorted(set(channels)))
    return (template.replace("<!--SCENARIOS-->", "".join(options))
            .replace("<!--CHANNELS-->", channel_options)
            .replace("<!--DASHBOARD_SCRIPT-->", "<script>" + script + "</script>"))
