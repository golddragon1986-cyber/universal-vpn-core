"""Rewrite GeoSite selectors using equivalent local Mihomo rule providers."""

from service_rule_conditions import LOGICAL_TYPES, _clauses


_DNS_POLICIES = ("nameserver-policy", "proxy-server-nameserver-policy")
_SNIFFER_FIELDS = ("force-domain", "skip-domain")
_HOST_PRESENT = "DOMAIN-REGEX,.+"


def _group(kind, clauses):
    return kind + ",(" + ",".join(f"({clause})" for clause in clauses) + ")"


def _rewrite_condition(condition, replace):
    kind, separator, payload = condition.partition(",")
    kind = kind.strip().upper()
    if not separator:
        return condition
    if kind == "GEOSITE":
        # Mihomo ignores trailing parameters on GEOSITE, including no-resolve.
        selector = payload.split(",", 1)[0].strip()
        return replace(selector) or condition
    if kind not in LOGICAL_TYPES:
        return condition
    children = _clauses(payload.strip())
    rewritten = [_rewrite_condition(child, replace) for child in children]
    return _group(kind, rewritten) if rewritten != children else condition


def _rewrite_rule(rule, replace):
    kind, separator, rest = rule.partition(",")
    if not separator:
        return rule
    kind = kind.strip().upper()
    if kind in LOGICAL_TYPES:
        payload, separator, target = rest.rpartition(",")
        # Mihomo reads the last field as the target and accepts parameters
        # only on leaf conditions inside the logical payload.
        if not payload.rstrip().endswith(")"):
            return rule
    elif kind == "GEOSITE":
        payload, separator, target = rest.partition(",")
    else:
        return rule
    if not separator:
        return rule
    condition = kind + "," + payload
    rewritten = _rewrite_condition(condition, replace)
    if rewritten == condition:
        return rule
    if kind == "GEOSITE":
        target = target.split(",", 1)[0]
    return rewritten + "," + target


def _domain_selectors(value):
    prefix, _, selectors = value.partition(":")
    if prefix.lower() != "geosite":
        return ()
    group = tuple(selector.strip() for selector in selectors.split(","))
    # Domain list consumers have no equivalent for an inverted matcher.
    return group if all(selector and not selector.startswith("!") for selector in group) else ()


def _rewrite_domains(dns, sniffer, replace):
    if dns is not None:
        dns = dict(dns)
        for field in _DNS_POLICIES:
            if field not in dns:
                continue
            policy = dns[field]
            rewritten = {}
            for key, servers in policy.items():
                selectors = _domain_selectors(key)
                name = (replace(selectors) if selectors else None) or key
                if name != key and (name in policy or name in rewritten):
                    name = key
                rewritten[name] = servers
            dns[field] = rewritten
    if sniffer is not None:
        sniffer = dict(sniffer)
        for field in _SNIFFER_FIELDS:
            if field not in sniffer:
                continue
            domains = []
            for value in sniffer[field]:
                selectors = _domain_selectors(value)
                domains.append((replace(selectors) if selectors else None) or value)
            sniffer[field] = domains
    return dns, sniffer


def collect(rules, dns=None, sniffer=None):
    """Return the positive selectors to export, retaining their GeoSite attributes."""
    selectors = set()

    def remember(selector):
        positive = selector.removeprefix("!")
        if positive:
            selectors.add(positive)

    for rule in rules:
        _rewrite_rule(rule, remember)
    _rewrite_domains(dns, sniffer, selectors.update)
    return selectors


def convert(rules, dns=None, sniffer=None, *, providers_by_selector):
    """Return rewritten rules, DNS, sniffer and the generated provider definitions."""
    providers = {}

    def definitions(selectors):
        merged = {}
        for selector in selectors:
            choices = providers_by_selector.get(selector)
            if not choices:
                return {}
            for name, spec in choices.items():
                previous = merged.get(name, providers.get(name))
                if previous is not None and previous != spec:
                    raise ValueError(f"Несовместимые определения набора GeoSite: {name}")
                merged[name] = spec
        providers.update(merged)
        return merged

    def rule_condition(selector):
        inverse = selector.startswith("!")
        choices = definitions((selector.removeprefix("!"),))
        if not choices:
            return None
        matches = [f"RULE-SET,{name}" for name in choices]
        condition = matches[0] if len(matches) == 1 else _group("OR", matches)
        # The native matcher returns false for a connection without a hostname,
        # even for an inverted selector or a regex that can match an empty string.
        if inverse:
            condition = _group("NOT", [condition])
        if inverse or any(spec.get("behavior") == "classical" for spec in choices.values()):
            condition = _group("AND", [_HOST_PRESENT, condition])
        return condition

    def domain_condition(selectors):
        choices = definitions(selectors)
        return "rule-set:" + ",".join(choices) if choices else None

    rules = [_rewrite_rule(rule, rule_condition) for rule in rules]
    dns, sniffer = _rewrite_domains(dns, sniffer, domain_condition)
    return rules, dns, sniffer, providers
