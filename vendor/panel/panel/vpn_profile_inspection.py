"""Read-only view of provider rules and the installed profile configuration."""

import re

_RULE_FIELDS = (
    "domain", "ip", "network", "port", "protocol", "source", "sourceIP",
    "sourcePort", "localIP", "localPort", "inboundTag", "outboundTag",
    "balancerTag", "ruleTag",
)


def _fields(value):
    """Keep only scalar match expressions, with no nested settings."""
    if isinstance(value, list):
        return [item for item in value if isinstance(item, str) or type(item) is int]
    return [value] if isinstance(value, str) or type(value) is int else []


def source_policy_snapshot(profile):
    """Persist the relevant provider rules without saving the original profile."""
    routing = profile.get("routing")
    dns = profile.get("dns")
    if not isinstance(routing, dict) and not isinstance(dns, dict):
        return None

    original = routing.get("rules", []) if isinstance(routing, dict) else []
    rules = []
    for rule in original if isinstance(original, list) else ():
        if not isinstance(rule, dict):
            continue
        visible = {key: values for key in _RULE_FIELDS if (values := _fields(rule.get(key)))}
        other = sorted(key for key in rule if key not in _RULE_FIELDS and key != "type"
                       and re.fullmatch(r"[a-zA-Z][a-zA-Z0-9_]{0,40}", key))
        if other:
            visible["other_fields"] = other
        rules.append(visible)

    assets = set()
    servers = dns.get("servers", []) if isinstance(dns, dict) else []
    domain_rules = [match for rule in rules for match in rule.get("domain", [])]
    for server in servers if isinstance(servers, list) else ():
        if isinstance(server, dict):
            domain_rules.extend(_fields(server.get("domains")))
    if any(isinstance(match, str) and match.startswith("geosite:") for match in domain_rules):
        assets.add("GeoSite.dat")
    if any(isinstance(match, str) and match.startswith("geoip:") for rule in rules
           for key in ("ip", "source", "sourceIP", "localIP") for match in rule.get(key, [])):
        assets.add("GeoIP.dat")
    return {"rules": rules, "assets": sorted(assets)}


def inspect_subscription(subscription, nodes):
    """Combine the last provider snapshot with the saved operational routes."""
    from profile_scenario_store import source_policy
    from vpn_profile_runtime import geo_asset_details, profile_model, running_profile_rules

    routes = {node["proxy"]["name"]: node for node in nodes if node.get("provider_profile")}
    profiles = []

    def item(name, source, node):
        model = profile_model(node) or {}
        effective_rules, omitted_rules = running_profile_rules(node)
        dns = model.get("dns", {})
        dns_rules = [{"domains": [domain], "servers": servers if isinstance(servers, list) else [servers]}
                     for domain, servers in dns.get("nameserver-policy", {}).items()]
        if servers := dns.get("nameserver"):
            dns_rules.append({"domains": [], "servers": servers})
        return {
            "name": name,
            "state": "applied" if model else "unapplied",
            "provider_rules": source.get("rules"),
            "effective_rules": effective_rules,
            "assets": geo_asset_details(model, source.get("assets", ())),
            "omitted_rules": omitted_rules,
            "dns_rules": dns_rules,
        }

    for profile in subscription.get("provider_profiles", ()):
        node = routes.pop(profile.get("route"), {})
        source = source_policy(profile)
        if source or node:
            profiles.append(item(profile["name"], source, node))

    # A previous route can remain usable after the provider hides its profile.
    for name, node in routes.items():
        profiles.append(item(node.get("source_label") or name, {}, node))
    return profiles
