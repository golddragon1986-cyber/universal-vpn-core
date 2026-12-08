"""Normalize a provider's leastLoad policy and rank observed Mihomo outbounds."""

import math
import re
import time
from decimal import Decimal
from urllib.parse import urlsplit


_BURST_PROBE_URL = "https://connectivitycheck.gstatic.com/generate_204"
_PROBE_URL = "https://www.google.com/generate_204"
_DURATION_UNITS = {
    "ns": 1, "us": 1_000, "µs": 1_000, "μs": 1_000, "ms": 1_000_000,
    "s": 1_000_000_000, "m": 60_000_000_000, "h": 3_600_000_000_000,
}
_DURATION_PARTS = re.compile(r"([0-9]+(?:\.[0-9]*)?|\.[0-9]+)(ns|us|µs|μs|ms|s|m|h)")
_NUMBER_IN_TAG = re.compile(r"[0-9]+(?:\.[0-9]+)?")


def _duration_ns(value):
    if not isinstance(value, str) or not value or len(value) > 80:
        raise ValueError("Invalid leastLoad duration")
    unsigned = value[1:] if value.startswith(("-", "+")) else value
    if unsigned == "0":
        return 0
    parts = list(_DURATION_PARTS.finditer(unsigned))
    if not parts or sum(len(part.group()) for part in parts) != len(unsigned):
        raise ValueError("Invalid leastLoad duration")
    ns = sum(int(Decimal(n) * _DURATION_UNITS[unit]) for n, unit in (p.groups() for p in parts))
    if ns >= 2**63:
        raise ValueError("leastLoad duration is out of range")
    return -ns if value.startswith("-") else ns


def _integer(value):
    if type(value) is not int or not -(2**31) <= value < 2**31:
        raise ValueError("Invalid leastLoad count")
    return value


def _number(value):
    if type(value) not in (int, float) or not -3.4e38 <= value <= 3.4e38:
        raise ValueError("Invalid leastLoad number")
    return float(value)


def _object(value):
    if not isinstance(value, dict):
        raise ValueError("Invalid leastLoad object")
    return value


def _array(value):
    if not isinstance(value, list):
        raise ValueError("Invalid leastLoad array")
    return value


def _prefix_tags(tags, selectors):
    prefixes = _array(selectors)
    if any(not isinstance(prefix, str) for prefix in prefixes):
        raise ValueError("Invalid leastLoad outbound selector")
    return [tag for tag in tags if tag.startswith(tuple(prefixes))]


def _costs_by_tag(tags, rules):
    rules = [_object(rule) for rule in _array(rules)]
    for rule in rules:
        if rule.get("regexp"):
            # Provider regexes use Go's RE2, whose limits differ from Python re.
            raise ValueError("Regexp leastLoad costs are unsupported")
        if not isinstance(rule.get("match", ""), str):
            raise ValueError("Invalid leastLoad cost match")
        _number(rule.get("value", 0))
    costs = {}
    for tag in tags:
        for rule in rules:
            match = rule.get("match", "")
            if not match or match not in tag:
                continue
            weight = _number(rule.get("value", 0))
            if weight <= 0:
                number = _NUMBER_IN_TAG.search(match)
                weight = _number(float(number.group())) if number else 1.0
            costs[tag] = weight
            break
    return costs


def _probe_url(value):
    if not isinstance(value, str) or any(character.isspace() for character in value):
        raise ValueError("Invalid leastLoad probe URL")
    url = urlsplit(value)
    if url.scheme not in ("http", "https") or not url.hostname or url.username is not None:
        raise ValueError("Invalid leastLoad probe URL")
    return value


def _parse_probe(profile, tags):
    if "burstObservatory" in profile:
        observer = _object(profile["burstObservatory"])
        config = _object(observer.get("pingConfig", {}))
        interval = _duration_ns(config.get("interval", "0")) / 1e9
        timeout = _duration_ns(config.get("timeout", "0")) / 1e9
        sampling = _integer(config.get("sampling", 0))
        method = config.get("httpMethod") or "HEAD"
        if not isinstance(method, str) or method.strip() not in ("HEAD", "GET"):
            raise ValueError("Unsupported leastLoad probe method")
        connectivity = config.get("connectivity") or ""
        probe = {
            "mode": "burst",
            "url": _probe_url(config.get("destination") or _BURST_PROBE_URL),
            "connectivity": _probe_url(connectivity) if connectivity else "",
            "interval_seconds": max(10, interval) if interval else 60,
            "timeout_seconds": timeout if timeout > 0 else 5,
            "sampling": sampling if sampling > 0 else 10,
            "http_method": method.strip(),
        }
    else:
        observer = _object(profile.get("observatory", {}))
        interval = _duration_ns(observer.get("probeInterval", "0")) / 1e9
        probe = {
            "mode": "simple",
            "url": _probe_url(observer.get("probeURL") or observer.get("probeUrl") or _PROBE_URL),
            "connectivity": "",
            "interval_seconds": interval if interval > 0 else 10,
            "timeout_seconds": 5,
            "sampling": 1,
            "http_method": "GET",
            "concurrent": observer.get("enableConcurrency") is True,
        }
    return _prefix_tags(tags, observer.get("subjectSelector", [])), probe


def parse_policy(profile, *, balancer_tag=None):
    """Return one leastLoad balancer and its observation settings as JSON data.

    Pass a balancer tag when the profile defines several leastLoad balancers.
    Names in this policy are the provider's raw outbound tags.
    """
    routing = _object(_object(profile).get("routing", {}))
    balancers = [_object(item) for item in _array(routing.get("balancers", []))]
    selected = []
    for balancer in balancers:
        strategy = _object(balancer.get("strategy", {}))
        if str(strategy.get("type", "")).lower() == "leastload" and (
            balancer_tag is None or balancer.get("tag") == balancer_tag
        ):
            selected.append((balancer, _object(strategy.get("settings", {}))))
    if len(selected) != 1:
        raise ValueError("Expected one leastLoad balancer")
    balancer, settings = selected[0]
    tags = [_object(outbound).get("tag") for outbound in _array(profile.get("outbounds", []))]
    tags = [tag for tag in tags if isinstance(tag, str) and tag]
    if len(set(tags)) != len(tags):
        raise ValueError("Duplicate leastLoad outbound tag")
    candidates = _prefix_tags(tags, balancer.get("selector", []))
    observe, probe = _parse_probe(profile, tags)
    fallback = balancer.get("fallbackTag") or ""
    if not isinstance(fallback, str) or (fallback and fallback not in tags):
        raise ValueError("Unknown leastLoad fallback outbound")
    if not set(candidates).intersection(observe):
        raise ValueError("No matching leastLoad observations")
    baselines = [_duration_ns(value) for value in _array(settings.get("baselines", []))]
    return {
        "balancer_tag": balancer.get("tag", ""),
        "candidate_tags": candidates,
        "observe_tags": observe,
        "fallback_tag": fallback,
        "expected": max(0, _integer(settings.get("expected", 0))),
        "max_rtt_ms": max(0, _duration_ns(settings.get("maxRTT", "0"))) / 1e6,
        "baselines_ms": [value / 1e6 for value in baselines if value > 0],
        "tolerance": min(1.0, max(0.0, _number(settings.get("tolerance", 0)))),
        "cost_by_tag": _costs_by_tag(candidates, settings.get("costs", [])),
        "probe": probe,
    }


def _score_samples(policy, tag, samples, now):
    probe = policy["probe"]
    if probe["mode"] == "burst":
        capacity = probe["sampling"]
        oldest = now - 2 * probe["interval_seconds"] * capacity
        delays = [delay for timestamp, delay in samples[-capacity:] if oldest <= timestamp <= now]
        successes = [int(delay * 1e6) for delay in delays if delay is not None]
        if not successes:
            return None
        failures = len(delays) - len(successes)
        if policy["tolerance"] > 0 and failures / len(delays) > policy["tolerance"]:
            return None
        mean = sum(successes) // len(successes)
        variance = sum((delay - mean) ** 2 for delay in successes) / len(successes)
        deviation = int(math.sqrt(variance)) if len(successes) > 1 else mean // 2
        count = len(delays)
    else:
        if not samples or samples[-1][1] is None or samples[-1][0] > now:
            return None
        mean = deviation = int(samples[-1][1]) * 1_000_000
        failures = count = 1
    if policy["max_rtt_ms"] and mean // 1_000_000 >= int(policy["max_rtt_ms"]):
        return None
    weighted = int(deviation * math.sqrt(policy["cost_by_tag"].get(tag, 1)))
    return weighted, mean, failures, -count, tag


def rank_outbounds(policy, observations, *, now=None):
    """Return the preferred pool of provider tags or the fallback by itself.

    Observations map each provider tag to a sequence of completed probes in
    chronological order. Each probe is (monotonic seconds, RTT milliseconds).
    Use None as the RTT for a failed probe, and omit checks skipped during a
    shared connectivity outage. The caller chooses a pool member per flow.
    """
    current_time = time.monotonic() if now is None else now
    observed = set(policy["observe_tags"])
    ranked = []
    for tag in policy["candidate_tags"]:
        if tag in observed:
            score = _score_samples(policy, tag, observations.get(tag, ()), current_time)
            if score is not None:
                ranked.append(score)
    ranked.sort()
    expected = policy["expected"]
    count = min(len(ranked), expected or 1)
    if ranked and policy["baselines_ms"] and expected <= len(ranked):
        count = 0
        for baseline in policy["baselines_ms"]:
            count = max(count, sum(score[0] < int(baseline * 1e6) for score in ranked))
            if count >= (expected or 1):
                break
        count = max(count, expected)
    if count:
        return tuple(score[-1] for score in ranked[:count])
    return (policy["fallback_tag"],) if policy["fallback_tag"] else ()
