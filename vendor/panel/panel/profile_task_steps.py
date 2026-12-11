"""Measure and rank a user task's sources without changing any live pool."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext
import hashlib
from http.client import HTTPException
import time

import profile_pool_settings as settings
import proxy_manager
import vpn_balancers
from vpn_profile_policy import rank_outbounds
import vpn_profile_runtime as runtime


_CHANGED = "Группа серверов изменилась. Обновите страницу."
_UNAVAILABLE = "Профиль недоступен для проверки."


def source_model(db, keys):
    """Resolve the current sources. Only an unmixed profile may use its private probe."""
    import profile_pool_sources as sources

    selected = sources.resolve(db, "", keys)
    policy = sources.defaults()
    tags = list(selected)
    policy.update(balancer_tag="custom", candidate_tags=tags, observe_tags=tags)
    if original := sources.policy_for_group(db, keys[0]):
        if len(keys) == 1:
            policy["probe"] = dict(original["probe"])
        elif address := settings.public_address(original):
            policy["probe"] = {**policy["probe"], "url": address}
    return {"policy": policy, "proxies": {tag: row["proxy"] for tag, row in selected.items()}}, selected


def _selection(profile, group, keys):
    db = proxy_manager.read()
    if keys:
        model, selected = source_model(db, keys)
        # A provider may replace an endpoint under the same tag. Retain only
        # a fingerprint of its settings in the history and between steps.
        revision = hashlib.sha256(runtime._bytes([keys, model])).hexdigest()
        return model, selected, revision
    _, node, _ = vpn_balancers._profile_group(db, profile)
    model = settings.selected_model(node["provider_profile"], {"group": group})
    tags = settings.members(model, group)
    if not tags:
        raise ValueError(_CHANGED)
    # Endpoint replacements may keep the same tag. Never key samples by tag alone.
    revision = vpn_balancers._pool_revision({**node, "provider_profile": model})
    rows = {tag: {"profile": profile, "raw": tag, "proxy": model["proxies"][tag]} for tag in tags}
    return model, rows, revision


def _provider_delay(name, url, timeout):
    # USER-MANAGED also contains disabled individual connections, so there
    # is no need to enable them or launch a second core to probe them.
    try:
        delay = proxy_manager.delay(name, url=url, timeout_ms=round(timeout * 1000))
    except (OSError, ValueError, HTTPException):
        return None
    return delay if type(delay) is int and delay > 0 else None


def _batches(selected, probe):
    """Share live cores and start at most one temporary profile at a time."""
    live, cold = {}, {}
    public = not probe.get("connectivity") and settings.public_address({"probe": probe})
    for tag, row in selected.items():
        key = row["profile"].removeprefix("pool-")
        if not key or key in runtime._INSTANCES:
            live.setdefault(key, {})[tag] = row
        elif public and row.get("node"):
            # An identical managed node can be tested without starting the
            # unbound profile. Keep private probe URLs on their own core.
            live.setdefault("", {})[tag] = {"raw": row["node"]}
        else:
            cold.setdefault(key, {})[tag] = row
    for key, rows in cold.items():
        yield {**live, key: rows}
        live = {}
    if live:
        yield live


def _targets(batch, instances):
    targets = {tag: (None, row["raw"]) for tag, row in batch.get("", {}).items()}
    for key, instance in instances.items():
        if not instance or instance.stopped.is_set() or instance.process.poll() is not None:
            raise ValueError(_UNAVAILABLE)
        for tag, row in batch[key].items():
            proxy = instance.model["proxies"].get(row["raw"])
            if not proxy or {**proxy, "name": row["proxy"]["name"]} != row["proxy"]:
                raise ValueError(_CHANGED)
            targets[tag] = (instance.home, proxy["name"])
    return targets


def _measure(selected, probe, parallel):
    measurements = {}
    network_down = False
    timeout = probe["timeout_seconds"]

    def measure(target):
        tag, (home, name) = target
        delay = (_provider_delay(name, probe["url"], timeout) if home is None
                 else runtime._delay(home, name, probe["url"], timeout))
        return tag, (time.monotonic(), delay)

    with ThreadPoolExecutor(max_workers=min(parallel, len(selected))) as pool:
        for batch in _batches(selected, probe):
            keys = tuple(key for key in batch if key)
            pinned = runtime.manual_check(keys) if keys else nullcontext()
            with pinned:
                instances = {key: runtime._INSTANCES.get(key) for key in keys}
                targets = _targets(batch, instances)
                measurements.update(pool.map(measure, targets.items()))
                if (probe.get("connectivity") and instances
                        and any(measurements[tag][1] is None for tag in targets)):
                    home = next(iter(instances.values())).home
                    network_down = runtime._delay(home, "DIRECT", probe["connectivity"], timeout) is None
                if any(runtime._INSTANCES.get(key) is not obj or obj.stopped.is_set() or obj.process.poll() is not None
                       for key, obj in instances.items()):
                    raise ValueError(_CHANGED)
    return [(tag, *measurements[tag]) for tag in selected], network_down


class ProfileRun:
    def __init__(self, history, interval):
        self.history = history
        self.interval = interval
        # A rank step may only use a probe completed in this particular execution.
        self.probes = {}

    def execute(self, step_id, template, inputs):
        if template == "profile_probe":
            return self._probe(step_id, inputs)
        if template == "profile_rank":
            return self._rank(step_id, inputs)
        raise ValueError("Выберите шаблон для каждого шага.")

    def _probe(self, step_id, inputs):
        self.probes.pop(step_id, None)
        binding = inputs.get("profile"), inputs.get("group"), list(inputs.get("sources") or ())
        model, selected, revision = _selection(*binding)
        group = model["policy"]["balancer_tag"]
        fields = {name: inputs[name] for name in ("address", "mode", "timeout_ms", "sampling")}
        fields["parallel"] = inputs.get("parallel", 4)
        probe = settings.effective(model, settings.make_settings(model, group, fields))["probe"]
        measured, network_down = _measure(selected, probe, fields["parallel"])
        if _selection(*binding)[2] != revision:
            raise ValueError(_CHANGED)
        previous, samples = self.history.get(step_id, (None, {}))
        if revision != previous:
            samples = {}
        window, results = {}, {}
        for tag, timestamp, delay in measured:
            prior = samples.get(tag, ())
            if delay is not None or not network_down:
                prior += ((timestamp, delay),)
            window[tag] = prior[-inputs["sampling"]:]
            results[tag] = {"success": delay is not None, "time_ms": delay if delay is not None else -1}
        self.history[step_id] = revision, window
        scoring = {"mode": inputs["mode"], "sampling": inputs["sampling"], "interval_seconds": self.interval}
        self.probes[step_id] = binding, revision, scoring, window
        times = [value["time_ms"] for value in results.values() if value["success"]]
        return {"success": bool(times), "time_ms": min(times, default=-1), "successful_count": len(times),
                "failed_count": len(results) - len(times), "results": results}

    def _rank(self, step_id, inputs):
        source = self.probes.get(inputs["probe_step"])
        if source is None:
            raise ValueError("Шаг проверки серверов не выполнен в этом запуске.")
        binding, revision, probe, window = source
        model, _, current = _selection(*binding)
        group = model["policy"]["balancer_tag"]
        if current != revision:
            raise ValueError(_CHANGED)
        fields = {name: inputs[name] for name in ("expected", "max_rtt_ms", "tolerance", "baselines",
                                                 "costs", "fallback")}
        policy = settings.effective(model, settings.make_settings(model, group, fields))
        # The task measures the named group, independently of the provider's observatory selectors.
        tags = list(window)
        ranked = rank_outbounds({**policy, "probe": probe, "candidate_tags": tags, "observe_tags": tags}, window)
        # A provider can designate a built-in route as its fallback. It is not a VPN server.
        selected = tuple(tag for tag in ranked if tag in model["proxies"]
                         and model["proxies"][tag].get("type") not in ("direct", "reject"))
        last, previous = self.history.get(step_id, (None, ()))
        changed = selected != (previous if last == revision else ())
        self.history[step_id] = revision, selected
        return {"success": True, "changed": changed, "selected_count": len(selected), "selected": list(selected)}
