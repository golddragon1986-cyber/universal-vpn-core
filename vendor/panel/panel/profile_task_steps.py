"""Measure and rank a subscription group for a user task without changing its live pool."""

from concurrent.futures import ThreadPoolExecutor
import time

import profile_pool_settings as settings
import proxy_manager
import vpn_balancers
from vpn_profile_policy import rank_outbounds
import vpn_profile_runtime as runtime


_CHANGED = "Группа серверов изменилась. Обновите страницу."
_UNAVAILABLE = "Профиль недоступен для проверки."


def _group(profile, group):
    key, node, _ = vpn_balancers._profile_group(proxy_manager.read(), profile)
    model = settings.selected_model(node["provider_profile"], {"group": group})
    if model["policy"].get("balancer_tag") != group or not settings.members(model, group):
        raise ValueError(_CHANGED)
    # Endpoint replacements may keep the same tag. Never key samples by tag alone.
    revision = vpn_balancers._pool_revision({**node, "provider_profile": model})
    return key, model, revision


def _measure(key, model, tags, probe):
    timeout = probe["timeout_seconds"]
    with runtime.manual_check((key,)):
        instance = runtime._INSTANCES.get(key)
        if not instance or instance.stopped.is_set() or instance.process.poll() is not None:
            raise ValueError(_UNAVAILABLE)
        proxies = model["proxies"]
        if any(instance.model["proxies"].get(tag) != proxies[tag] for tag in tags):
            raise ValueError(_CHANGED)

        def measure(tag):
            delay = runtime._delay(instance.home, proxies[tag]["name"], probe["url"], timeout)
            return tag, time.monotonic(), delay

        with ThreadPoolExecutor(max_workers=min(4, len(tags))) as pool:
            measurements = list(pool.map(measure, tags))
        network_down = (probe.get("connectivity") and any(delay is None for _, _, delay in measurements)
                        and runtime._delay(instance.home, "DIRECT", probe["connectivity"], timeout) is None)
        if (runtime._INSTANCES.get(key) is not instance or instance.stopped.is_set()
                or instance.process.poll() is not None):
            raise ValueError(_CHANGED)
    return measurements, network_down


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
        profile, group = inputs["profile"], inputs["group"]
        key, model, revision = _group(profile, group)
        tags = settings.members(model, group)
        fields = {name: inputs[name] for name in ("address", "mode", "timeout_ms", "sampling")}
        probe = settings.effective(model, settings.make_settings(model, group, fields))["probe"]
        measured, network_down = _measure(key, model, tags, probe)
        if _group(profile, group)[2] != revision:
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
        self.probes[step_id] = profile, group, revision, scoring, window
        times = [value["time_ms"] for value in results.values() if value["success"]]
        return {"success": bool(times), "time_ms": min(times, default=-1), "successful_count": len(times),
                "failed_count": len(tags) - len(times), "results": results}

    def _rank(self, step_id, inputs):
        source = self.probes.get(inputs["probe_step"])
        if source is None:
            raise ValueError("Шаг проверки серверов не выполнен в этом запуске.")
        profile, group, revision, probe, window = source
        _, model, current = _group(profile, group)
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
