"""Periodically refresh subscriptions and maintain their LOADBALANCE membership."""

import concurrent.futures
import hashlib
import json
import time
from datetime import datetime, timezone
from urllib.request import urlopen

import proxy_manager as manager
import vpn_clients as clients
import vpn_subscriptions as subscriptions
import vpn_geoip
import vpn_traffic


CHECK_INTERVAL = 30
CANDIDATE_BATCH = 8


def snapshot(db, sid):
    sub = db.get("subscriptions", {}).get(sid, {})
    settings = sub.get("automation", {})
    nodes = [node for node in db["nodes"] if node.get("subscription") == sid]
    return sub, settings, nodes


def signature(data):
    return hashlib.sha256(json.dumps(data, sort_keys=True).encode()).hexdigest()


def balance_snapshot(db, nodes):
    overrides = db.get("balance_overrides", {})
    return [nodes, {name: overrides[name] for node in nodes
                    if (name := node["proxy"]["name"]) in overrides}]


def refresh_due(sub, settings):
    try:
        updated = datetime.strptime(sub["updated"], "%Y-%m-%d %H:%M UTC")
        age = time.time() - updated.replace(tzinfo=timezone.utc).timestamp()
        return age >= settings["refresh"] * 60
    except (KeyError, ValueError):
        return True


def info_due(sub):
    seconds = subscriptions.usage_interval(sub) * 60
    if not seconds:
        return False
    try:
        updated = datetime.strptime(sub["usage_updated"], "%Y-%m-%d %H:%M UTC")
        return time.time() - updated.replace(tzinfo=timezone.utc).timestamp() >= seconds
    except (KeyError, ValueError):
        return True


def has_enabled_node(db, nodes):
    overrides = db.get("balance_overrides", {})
    return any(not node.get("stale") and overrides.get(node["proxy"]["name"], node.get("balance", True))
               for node in nodes)


def apply(task, *, before_apply=None, report=None):
    sid = task["subscription"]
    with clients.LOCK:
        db = manager.read()
        sub, settings, nodes = snapshot(db, sid)
        if not settings.get("enabled") or settings != task["settings"]:
            return "Настройки изменились, автоматическое действие пропущено."
        if task["operation"] == "refresh":
            if refresh_due(sub, settings):
                return subscriptions.refresh(sid,before_apply=before_apply,report=report)
            return "Подписка уже обновлена."
        if sub.get("balance_paused"):
            return "Автобалансировка подписки приостановлена."
        if time.time() - task["checked_at"] > 2 * CHECK_INTERVAL or signature(balance_snapshot(db, nodes)) != task["signature"]:
            return "Состав подписки изменился или результаты проверки устарели."
        enabled, disabled = set(task["enable"]), set(task["disable"])
        changes = {
            node["proxy"]["name"]: name in enabled
            for node in nodes
            if (name := node["proxy"]["name"]) in enabled | disabled
        }
        old = json.loads(json.dumps(db))
        for node in nodes:
            name = node["proxy"]["name"]
            if name in changes:
                node["balance"] = changes[name]
                db.get("balance_overrides", {}).pop(name, None)
        try:
            manager.put(manager.DB, db)
            manager.sync()
        except Exception:
            manager.put(manager.DB, old)
            manager.sync()
            raise
        return f"В баланс добавлено: {len(enabled)}. Исключено: {len(disabled)}."


def probe(name):
    try:
        delay = manager.delay(name, expected=204)
        return delay if type(delay) in (float, int) and delay > 0 else None
    except (OSError, ValueError):
        return None


def core_ready():
    with urlopen(manager.API + "/version", timeout=3) as response:
        return response.status == 200


TRAFFIC_WINDOW = 300
FAILURE_LIMIT = 5


def traffic_deltas(state, names, now):
    sample = vpn_traffic.snapshot()
    clocks = state.setdefault("active_since", {})
    state["active_since"] = {name: clocks.get(name, now) for name in names}
    history = state.setdefault("traffic", [])
    if sample["status"] != "Обновляется" or (history and now - history[-1][0] > 2 * CHECK_INTERVAL):
        history.clear()
    if sample["status"] != "Обновляется":
        return {}
    totals = {name: sum(sample["servers"].get(name, {}).values()) for name in names}
    history.append((now, totals))
    while len(history) > 1 and history[1][0] <= now - TRAFFIC_WINDOW:
        history.pop(0)
    stamp, baseline = history[0]
    if stamp > now - TRAFFIC_WINDOW:
        return {}
    return {name: value - baseline[name] for name, value in totals.items()
            if name in baseline and state["active_since"][name] <= stamp and value >= baseline[name]}


def check(pool, settings, nodes, state, overrides=None):
    if not nodes or not core_ready():
        return None
    overrides = overrides or {}
    by_name = {node["proxy"]["name"]: node for node in nodes}
    keys = {name: signature(node["proxy"]) for name, node in by_name.items()}
    previous_keys = state.get("keys", {})
    changed = {name for name, key in keys.items() if previous_keys.get(name) != key}
    state["keys"] = keys
    if changed:
        state.pop("traffic", None)
        state.pop("active_since", None)
    countries = vpn_geoip.countries([subscriptions.node_host(node) for node in nodes]) if settings.get("excluded_countries") else {}
    excluded = {name for name, node in by_name.items() if
                name in settings.get("excluded_nodes", ()) or
                subscriptions.node_protocol(node) in settings.get("excluded_protocols", ()) or
                countries.get(subscriptions.node_host(node)) in settings.get("excluded_countries", ())}
    active = {name for name, node in by_name.items() if overrides.get(name, node.get("balance", False))}
    names = [name for name in by_name if name in active and name not in excluded]
    results = dict(zip(names, pool.map(probe, names)))
    if not core_ready():
        return None
    now = time.monotonic()
    previous = state.get("failures", {})
    failures = {name: (previous.get(name, 0) if name not in changed else 0) + 1
                for name in names if results[name] is None}
    state["failures"] = failures
    retiring = {name for name, count in failures.items() if count > FAILURE_LIMIT}
    factor = settings.get("traffic_factor", 0)
    if factor:
        traffic = traffic_deltas(state, names, now)
        leader = max((volume for name, volume in traffic.items() if results[name] is not None), default=0)
        if leader:
            retiring.update(name for name, volume in traffic.items() if volume * factor <= leader)
    retired = state.setdefault("retired", set())
    retired.intersection_update(by_name.keys() - changed)
    retired.update(retiring)
    eligible = sorted((name for name in names if name not in retiring), key=lambda name: results[name] is None)
    target = settings["target"]
    disable = retiring | (active & excluded) | set(eligible[target:])
    slots = max(0, target - len(eligible))
    enable = []
    if slots:
        candidates = {name for name, node in by_name.items()
                      if name not in active and name not in excluded and not node.get("stale")
                      and not node.get("replacement_for")}
        first_pass = candidates - retired
        seen = state.setdefault("candidate_seen", set())
        seen.intersection_update(first_pass - changed)
        batch = sorted(first_pass - seen)[:CANDIDATE_BATCH]
        if not batch:
            fallback = sorted(candidates & retired)
            cursor = state.get("retired_cursor", 0) % max(1, len(fallback))
            batch = (fallback[cursor:] + fallback[:cursor])[:CANDIDATE_BATCH]
            state["retired_cursor"] = cursor + len(batch)
            seen.clear()
        else:
            seen.update(batch)
        passing = [(delay, name) for name, delay in zip(batch, pool.map(probe, batch)) if delay is not None]
        enable = [name for _, name in sorted(passing)[:slots]]
    else:
        state.pop("candidate_seen", None)
    if enable or disable:
        return {"operation": "balance", "enable": enable, "disable": sorted(disable),
                "signature": signature(balance_snapshot({"balance_overrides": overrides}, nodes)), "checked_at": time.time()}
    return None


def watch(queue):
    states = {}
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        while not queue.stop.is_set():
            try:
                db = manager.read()
                configured = db.get("subscriptions", {})
                states = {sid: state for sid, state in states.items()
                          if configured.get(sid, {}).get("automation", {}).get("enabled")}
                for sid in configured:
                    sub, settings, nodes = snapshot(db, sid)
                    if not settings.get("enabled"):
                        continue
                    state = states.setdefault(sid, {})
                    if job := state.get("job"):
                        with queue.db() as conn:
                            row = conn.execute("SELECT status FROM jobs WHERE id=?", (job,)).fetchone()
                        if row and row["status"] in ("queued", "running"):
                            continue
                        state.pop("job", None)
                    if state.get("settings") != settings:
                        state.clear()
                        state["settings"] = settings
                    now = time.monotonic()
                    refresh = now >= state.get("next_refresh", 0) and refresh_due(sub, settings)
                    if refresh:
                        state["next_refresh"] = now + min(300, settings["refresh"] * 60)
                        task = {"operation": "refresh"}
                    elif sub.get("balance_paused"):
                        continue
                    else:
                        try:
                            task = check(pool, settings, nodes, state, db.get("balance_overrides"))
                        except OSError:
                            state.pop("failures", None)
                            continue
                    if task:
                        task.update(subscription=sid, settings=settings)
                        label = ("Автообновление подписки" if refresh else "Автобалансировка подписки")
                        state["job"] = queue.submit(label, {"path": "/action", "body": "",
                                                            "subscription_automation": task})
            except Exception as error:
                print("Subscription automation:", type(error).__name__, flush=True)
            queue.stop.wait(CHECK_INTERVAL)


def watch_info(stop, mutation_lock):
    """Poll provider metadata independently of queued configuration actions."""
    last_attempt = {}
    while not stop.is_set():
        try:
            db = manager.read()
            configured = db.get("subscriptions", {})
            last_attempt = {sid: stamp for sid, stamp in last_attempt.items() if sid in configured}
            for sid in configured:
                if stop.is_set():
                    break
                sub, _, nodes = snapshot(db, sid)
                interval = subscriptions.usage_interval(sub) * 60
                now = time.monotonic()
                if (not interval or not has_enabled_node(db, nodes) or not info_due(sub)
                        or now - last_attempt.get(sid, float("-inf")) < interval):
                    continue
                last_attempt[sid] = now
                try:
                    subscriptions.refresh_info(sid, automatic=True, commit_lock=mutation_lock)
                except Exception as error:
                    print("Subscription metadata refresh:", type(error).__name__, flush=True)
        except Exception as error:
            print("Subscription metadata scheduler:", type(error).__name__, flush=True)
        stop.wait(CHECK_INTERVAL)
