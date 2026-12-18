"""Read-only invariants for the 0.77b -> 0.8b data volume.

The caller first verifies a byte-for-byte copy of the entire stopped volume.
After boot, compare the authoritative settings and cumulative counters only.
Snapshots contain private accounting keys. Keep them out of logs.
"""
from __future__ import annotations

import hashlib
import json
from uuid import UUID


class StateError(ValueError):
    """Fixed diagnostic strings only. Never include a key, URL or secret."""


_ACTIVE = "native/active.json"
_TRAFFIC = "native/traffic.json"
_USAGE = "native/usage.json"
_JOURNAL = "native/router-pending.json"
_STABLE = ("native/catalog.json", "clients/routeros.json", ".subscription-hwid",
           "native/.backup-key", "native/core-log.json")
CHECK_FILES = (_ACTIVE, _TRAFFIC, _USAGE, _JOURNAL, *_STABLE)
AXES = ("clients", "nodes", "routes", "rules")
_DIRECTIONS = ("download", "upload")
_MAX = (1 << 64) - 1
_RULES = {name.replace("-", ""): name for name in (
    "DOMAIN-SUFFIX", "DOMAIN-KEYWORD", "DOMAIN-REGEX", "SRC-GEOIP", "RULE-SET",
    "IP-CIDR", "IP-CIDR6", "SRC-IP-CIDR", "SRC-PORT", "DST-PORT", "IN-PORT",
    "PROCESS-NAME", "PROCESS-PATH",
)}


def _require(ok, message="Некорректные данные панели"):
    if not ok:
        raise StateError(message)


def _uint(n):
    _require(type(n) is int and 0 <= n <= _MAX, "Некорректный счётчик или время замера")
    return n


def _object(value):
    _require(isinstance(value, dict))
    return value


def _unique(items):
    result = dict(items)
    _require(len(result) == len(items), "Повторяющееся поле в файле панели")
    return result


def _parse(raw):
    # Same limit as native::read. No exception with an embedded JSON excerpt.
    _require(isinstance(raw, bytes) and 0 < len(raw) <= 8 * 1024 * 1024,
             "Отсутствует, пуст или слишком велик файл данных панели")
    try:
        return _object(json.loads(raw.decode("utf-8"), object_pairs_hook=_unique,
                                  parse_constant=lambda _: _require(False)))
    except (ValueError, RecursionError):
        raise StateError("Некорректный файл данных панели") from None


def _digest(obj):
    try:
        data = json.dumps(obj, sort_keys=True, separators=(",", ":"), allow_nan=False)
    except (ValueError, TypeError, RecursionError):
        raise StateError("Не удалось сверить настройки") from None
    return hashlib.sha256(data.encode()).hexdigest()


def _rule_key(name):
    # meter.rs normalizes old controller enum spellings when loading the file.
    upper = name.upper()
    return _RULES.get(upper.replace("-", "").replace("_", ""), upper)


def _totals(doc):
    doc = _object(doc)
    _require(not doc.get("save_error"), "Панель не смогла сохранить счётчики трафика")
    result = {}
    if doc.get("since") is not None:
        result["since"] = _uint(doc["since"])
    for axis in AXES:
        if doc.get(axis) is None:
            continue
        rows = result[axis] = {}
        for key, row in _object(doc[axis]).items():
            _require(isinstance(key, str) and key and isinstance(row, dict),
                     "Некорректная запись трафика")
            if axis == "rules":
                key = _rule_key(key)
            bucket = rows.setdefault(key, {})
            for field in _DIRECTIONS:
                n = _uint(row.get(field))
                bucket[field] = min(_MAX, bucket.get(field, 0) + n)
    return result


def check_traffic(before: dict, after: dict) -> None:
    """Compare native/status.traffic or decoded native/traffic.json in time order."""
    old, new = _totals(before), _totals(after)
    if "since" in old:
        _require(new.get("since") == old["since"], "Изменилось начало учёта трафика")
    for axis in AXES:
        for key, row in old.get(axis, {}).items():
            current = new.get(axis, {}).get(key)
            _require(current and all(current[k] >= row[k] for k in _DIRECTIONS),
                     "Утрачена статистика или уменьшились счётчики " + axis)


def _usage(active, files):
    # Only current, periodically refreshed subscriptions have durable samples.
    # vpn/usage.rs drops obsolete cache entries and replaces a sample on refresh.
    if _USAGE not in files:
        return {}
    cache = _parse(files[_USAGE])
    vpn = _object(active["modules"].get("vpn") or {})
    result = {}
    for sid, sub in _object(vpn.get("subscriptions") or {}).items():
        _object(sub)
        minutes = sub.get("usage_interval")
        if type(minutes) is not int or not 1 <= minutes <= 10080:
            continue
        url, mode = sub.get("url"), sub.get("profile") or "standard"
        if not isinstance(url, str) or not url or mode not in ("standard", "happ", "happ-hwid"):
            continue
        if mode == "happ-hwid" and not vpn.get("hwid") and ".subscription-hwid" not in files:
            continue
        key = hashlib.sha256(f"{sid}\n{url.strip()}\n{mode}".encode()).hexdigest()
        if key in cache:
            sample = _object(cache[key])
            stamp = _uint(sample.get("updated"))
            if stamp > _uint(sub.get("usage_updated") or sub.get("updated") or 0):
                result[key] = (stamp, _digest(sample))
    return result


def snapshot(files: dict[str, bytes]) -> dict:
    """Input keys are paths relative to /etc/mihomo, as listed in CHECK_FILES."""
    _require(_JOURNAL not in files, "Осталась незавершённая транзакция RouterOS")
    _require(_ACTIVE in files, "Отсутствует native/active.json")
    active = _parse(files[_ACTIVE])
    _object(active.get("modules"))
    view = _object(active.get("view", {}))
    _require(active.get("staged") is None and view.get("draft") is None,
             "Примените или отмените черновик панели перед обновлением")
    for key in ("id", "channel"):
        _require(isinstance(active.get(key), str) and active[key], "Не задан сценарий или маршрут")
    # native::prepare rebuilds view, revision, run.json, pool and model at boot.
    settings = {k: active.get(k) for k in ("id", "channel", "modules", "edits", "overrides")}
    fixed = {}
    for key in _STABLE:
        if key in files:
            raw = files[key]
            _require(isinstance(raw, bytes), "Недоступен служебный файл панели")
            fixed[key] = hashlib.sha256(raw).hexdigest()
    traffic = _totals(_parse(files[_TRAFFIC])) if _TRAFFIC in files else {}
    return {"settings": _digest(settings), "active": active["id"], "channel": active["channel"],
            "files": fixed, "traffic": traffic, "usage": _usage(active, files)}


def verify(before: dict, after: dict, *, status=None) -> None:
    """Verify a rebooted volume. A live status may lag the on-disk snapshot."""
    _require(before["settings"] == after["settings"], "Изменились настройки, сценарий или маршрут")
    for key, digest in before["files"].items():
        _require(after["files"].get(key) == digest, "Изменился или пропал служебный файл " + key)
    for key, old in before["usage"].items():
        current = after["usage"].get(key)
        _require(current and (current == old or current[0] > old[0]),
                 "Пропал или устарел сохранённый замер подписки")
    check_traffic(before["traffic"], after["traffic"])
    if status is not None:
        status = _object(status)
        _require(status.get("active") == before["active"] and status.get("channel") == before["channel"],
                 "Запущен другой сценарий или маршрут")
        _require(not status.get("pending"), "После обновления обнаружен черновик")
        check_traffic(before["traffic"], status.get("traffic"))


def traffic_for_rollback(before_bytes: bytes | None, after_bytes: bytes | None) -> bytes | None:
    """Keep new traffic only when the candidate's core ledger proves the delta.

    Both versions persist the same four axes. A new process starts a new
    session at zero. Never sum two cumulative files, and never rely on a
    wall clock alone. A stale, partial or ambiguous candidate loses priority
    to the exact original stopped checkpoint, including its cursor.
    """
    if not after_bytes or before_bytes == after_bytes:
        return before_bytes
    try:
        before = _parse(before_bytes) if before_bytes is not None else {}
        after = _parse(after_bytes)
        check_traffic(before, after)
        _require("since" in after and after["since"] is not None and after["source"] == "core")
        cursor = _object(after["_cursor"])
        session = cursor["session"]
        _require(isinstance(session, str) and str(UUID(session)) == session)
        _require(session != _object(before.get("_cursor") or {}).get("session"))
        totals = _object(cursor["totals"])
        _require(set(totals) == set(AXES) and type(cursor["capped"]) is bool)
        old, new = _totals(before), _totals(after)
        increased = False
        for axis in AXES:
            expected = old.get(axis, {})
            for key, pair in _object(totals[axis]).items():
                _require(key and isinstance(pair, list) and len(pair) == 2)
                down, up = map(_uint, pair)
                if not down and not up:
                    continue
                increased = True
                if axis == "rules":
                    key = _rule_key(key)
                if len(key.encode()) > 256 or (key not in expected and len(expected) >= 1024):
                    key = "__other__"
                row = expected.setdefault(key, {"download": 0, "upload": 0})
                row["download"] = min(_MAX, row["download"] + down)
                row["upload"] = min(_MAX, row["upload"] + up)
            _require(expected == new.get(axis, {}))
        return after_bytes if increased else before_bytes
    except (ValueError, TypeError, KeyError, RecursionError):
        return before_bytes
