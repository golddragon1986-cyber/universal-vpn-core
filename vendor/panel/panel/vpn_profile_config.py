"""Translate compatible provider profiles into a private Mihomo configuration."""

from collections import Counter
import ipaddress
import re
from urllib.parse import urlsplit

from vpn_profile_policy import parse_policy


POOL = "PROFILE-POOL"
DNS_INHERIT = "INHERIT"
DNS_REJECT = "rcode://refused"
DNS_FAILURE = "rcode://server_failure"
BITTORRENT_RULE = "PROTOCOL,bittorrent,DIRECT"
DOMAIN_TYPES = {
    "full": "DOMAIN", "domain": "DOMAIN-SUFFIX", "keyword": "DOMAIN-KEYWORD",
    "regexp": "DOMAIN-REGEX", "geosite": "GEOSITE",
}


def _atom(value, *, logical=False):
    if not isinstance(value, str) or not value or any(c in value for c in ",\r\n\x00"):
        raise ValueError("Invalid profile rule value")
    if logical and ("(" in value or ")" in value):
        raise ValueError("Unsupported parentheses in a compound profile rule")
    return value


def _domain(value):
    prefix, separator, body = _atom(value).partition(":")
    if not separator:
        return "DOMAIN-KEYWORD", prefix
    if prefix not in DOMAIN_TYPES:
        raise ValueError("Unsupported profile domain matcher")
    return DOMAIN_TYPES[prefix], _atom(body)


def _logical(operator, values):
    if len(values) == 1:
        return values[0]
    return operator + ",(" + ",".join("(" + value + ")" for value in values) + ")"


def _ip_rule(value, source, resolve):
    if _atom(value).startswith("geoip:"):
        country = _atom(value[6:])
        inverse = country.startswith("!")
        country = _atom(country.removeprefix("!"), logical=True)
        rule = ("SRC-GEOIP" if source else "GEOIP") + "," + country
        if not source and not resolve:
            rule += ",no-resolve"
        return "NOT,((" + rule + "))" if inverse else rule
    address = ipaddress.ip_network(value, strict=False)
    return ("SRC-IP-CIDR" if source else "IP-CIDR") + "," + str(address) + (
        ",no-resolve" if not source and not resolve else "")


def _port_rule(value, name):
    if not isinstance(value, (str, int)):
        raise ValueError("Invalid profile port rule")
    ports = str(value).split(",")
    if any(not re.fullmatch(r"\d{1,5}(-\d{1,5})?", part.strip()) for part in ports):
        raise ValueError("Invalid profile port range")
    return name + "," + "/".join(part.strip() for part in ports)


def _rule_parts(rule, resolve):
    parts = []
    if domains := rule.get("domain"):
        parsed = [_domain(value) for value in domains]
        nested = len(parsed) > 1 or any(rule.get(key) for key in ("ip", "source", "port", "sourcePort", "network"))
        parts.append(_logical("OR", [kind + "," + _atom(value, logical=nested) for kind, value in parsed]))
    for key, source in (("ip", False), ("source", True)):
        if addresses := rule.get(key):
            parts.append(_logical("OR", [_ip_rule(value, source, resolve) for value in addresses]))
    for key, kind in (("port", "DST-PORT"), ("sourcePort", "SRC-PORT")):
        if value := rule.get(key):
            parts.append(_port_rule(value, kind))
    if value := rule.get("network"):
        networks = {part.strip() for part in _atom(value.replace(",", "/")).split("/")}
        if not networks <= {"tcp", "udp"}:
            raise ValueError("Unsupported profile transport rule")
        if len(networks) == 1:
            parts.append("NETWORK," + networks.pop())
    return parts


def _route_rules(routing, targets, balancer, inbound_tag):
    strategy = routing.get("domainStrategy", "AsIs")
    if strategy not in ("AsIs", "IPIfNonMatch", "IPOnDemand"):
        raise ValueError("Unsupported profile routing DNS strategy")

    def translate(resolve):
        rules = []
        for rule in routing.get("rules", []):
            inbound_tags = rule.get("inboundTag", [])
            if not isinstance(inbound_tags, list) or any(not isinstance(tag, str) for tag in inbound_tags):
                raise ValueError("Invalid profile inbound selector")
            if inbound_tags and inbound_tag not in inbound_tags:
                continue
            if (rule.get("type", "field") == "field" and rule.get("protocol") == ["bittorrent"]
                    and targets.get(rule.get("outboundTag")) == "DIRECT"
                    and not set(rule) - {"type", "ruleTag", "inboundTag", "protocol", "outboundTag"}):
                rules.append(BITTORRENT_RULE)
                continue
            if rule.get("type", "field") != "field" or set(rule) - {
                "type", "ruleTag", "domain", "ip", "source", "port", "sourcePort", "network", "inboundTag",
                "outboundTag", "balancerTag",
            }:
                raise ValueError("Unsupported profile routing condition")
            if rule.get("outboundTag"):
                destination = targets.get(rule["outboundTag"])
            else:
                destination = POOL if balancer and rule.get("balancerTag") == balancer else None
            if not destination:
                raise ValueError("Unsupported profile route destination")
            parts = _rule_parts(rule, resolve)
            match = _logical("AND", parts) if parts else "MATCH"
            if match.endswith(",no-resolve"):
                match = match.removesuffix(",no-resolve") + "," + destination + ",no-resolve"
            else:
                match += "," + destination
            rules.append(match)
            if not parts:
                break
        return rules

    rules = translate(strategy == "IPOnDemand")
    if strategy == "IPIfNonMatch" and not any(rule.startswith("MATCH,") for rule in rules):
        rules.extend(translate(True))
    return rules


def profile_default_target(model):
    return next((rule[6:] for rule in model.get("rules", ()) if rule.startswith("MATCH,")),
                model.get("default_target") or POOL)


def _dns_server(value, target):
    value = _atom(value)
    if value == "localhost":
        return "system#DIRECT"
    if value == "fakedns" or "#" in value:
        raise ValueError("Unsupported profile DNS server")
    if "://" in value:
        parsed = urlsplit(value)
        scheme = parsed.scheme.removesuffix("+local")
        if scheme not in ("udp", "tcp", "https", "tls", "quic") or not parsed.hostname or parsed.username:
            raise ValueError("Unsupported profile DNS transport")
        if parsed.scheme.endswith("+local"):
            target = "DIRECT"
        value = parsed._replace(scheme=scheme).geturl() if scheme != "udp" else parsed.netloc
    return value + "#" + (target or DNS_INHERIT)


def _dns_config(dns, target):
    if not dns:
        return {}, {}
    if set(dns) - {"servers", "hosts", "queryStrategy", "disableFallback", "disableFallbackIfMatch", "tag"}:
        raise ValueError("Unsupported profile DNS settings")
    query = dns.get("queryStrategy", "UseIP")
    if query not in ("UseIP", "UseIPv4"):
        raise ValueError("Unsupported profile DNS query strategy")
    nameservers, policy = [], {}
    for server in dns.get("servers", []):
        if isinstance(server, str):
            nameservers.append(_dns_server(server, target))
            continue
        if set(server) - {"address", "port", "domains", "skipFallback"}:
            raise ValueError("Unsupported profile DNS server settings")
        address = server["address"]
        if server.get("port") and "://" not in address:
            host = f"[{address}]" if ":" in address else address
            address = f"{host}:{int(server['port'])}"
        address = _dns_server(address, target)
        for domain in server.get("domains", []):
            kind, value = _domain(domain)
            prefix = {"DOMAIN": "", "DOMAIN-SUFFIX": "+.", "GEOSITE": "geosite:"}.get(kind)
            if prefix is None:
                raise ValueError("Unsupported domain matcher for profile DNS")
            policy.setdefault(prefix + value, []).append(address)
        if not server.get("skipFallback") and not (server.get("domains") and dns.get("disableFallback")):
            nameservers.append(address)
    config = {"enable": True, "ipv6": query == "UseIP", "nameserver": nameservers or ["system#" + DNS_INHERIT]}
    if policy:
        config["nameserver-policy"] = policy
    hosts = {}
    for domain, value in dns.get("hosts", {}).items():
        domain = _atom(domain)
        if domain.startswith("domain:"):
            domain = "+." + _atom(domain[7:])
        elif domain.startswith("full:"):
            domain = _atom(domain[5:])
        elif ":" in domain:
            raise ValueError("Unsupported profile DNS host match")
        hosts[domain] = [_atom(item) for item in value] if isinstance(value, list) else _atom(value)
    return config, hosts


def _local_inbound(profile):
    inbounds = profile.get("inbounds", [])
    return next((entry for entry in inbounds if entry.get("protocol") in ("socks", "mixed")),
                inbounds[0] if inbounds else {})


def _sniffer(inbound):
    sniff = inbound.get("sniffing", {})
    if not sniff.get("enabled"):
        return {}
    if set(sniff) - {"enabled", "destOverride", "routeOnly", "metadataOnly", "domainsExcluded"}:
        raise ValueError("Unsupported profile sniffing settings")
    protocols = {str(value).upper() for value in sniff.get("destOverride", [])}
    if not protocols <= {"HTTP", "TLS", "QUIC"} or sniff.get("metadataOnly"):
        raise ValueError("Unsupported profile sniffing protocol")
    config = {"enable": True, "parse-pure-ip": True, "override-destination": not sniff.get("routeOnly", False),
              "sniff": {protocol: {} for protocol in sorted(protocols)}}
    if excluded := sniff.get("domainsExcluded"):
        config["skip-domain"] = excluded
    return config


def _profile_pools(profile, balancers, primary, proxies, targets):
    """Keep alternative policies isolated, with outbound names local to this profile."""
    counts = Counter(item.get("tag", "") for item in balancers if isinstance(item.get("tag", ""), str))
    pools = {}
    for item in balancers:
        tag = item.get("tag", "")
        if not isinstance(tag, str) or counts[tag] != 1 or (not tag.strip() and len(balancers) > 1):
            continue
        try:
            # Parsing the whole list here lets a malformed unrelated group break the profile.
            policy = parse_policy({**profile, "routing": {"balancers": [item]}})
            if len(policy["candidate_tags"]) < 2 or not set(policy["candidate_tags"]) <= proxies.keys():
                raise ValueError("Profile pool requires several compatible outbounds")
            fallback = policy["fallback_tag"]
            if fallback and fallback not in targets:
                raise ValueError("Unsupported profile fallback destination")
        except ValueError:
            if tag == primary:
                raise
            continue
        # A manually selected group must never inherit an unrelated first outbound.
        pools[tag] = {"policy": policy, "fallback_target": targets.get(fallback, "REJECT")}
    if primary is None:
        referenced = {rule.get("balancerTag") for rule in profile["routing"].get("rules", ())
                      if rule.get("balancerTag") and not rule.get("outboundTag")}
        unbound = pools.keys() - referenced
        if len(unbound) == 1:
            primary = unbound.pop()
    if primary not in pools:
        raise ValueError("Expected one leastLoad balancer for this inbound")
    return pools.pop(primary)["policy"], pools


def compile_profile(profile):
    """Return a JSON-safe Mihomo model, or None for a plain endpoint profile."""
    from vpn_subscriptions import xray_vless

    try:
        routing = profile.get("routing", {})
        balancers = routing.get("balancers", [])
        if not (balancers or routing.get("rules") or profile.get("dns")):
            return None
        least_load = [item for item in balancers if isinstance(item, dict)
                      and isinstance(item.get("strategy"), dict)
                      and str(item["strategy"].get("type", "")).lower() == "leastload"]
        if balancers and not least_load:
            return None
        inbound = _local_inbound(profile)
        # A subscription can define extra groups for other inbounds. Resolve
        # this profile's group by its routing reference, never by list order.
        groups = {rule["balancerTag"] for rule in routing.get("rules", ())
                  if rule.get("balancerTag") and not rule.get("outboundTag")
                  and (not rule.get("inboundTag") or inbound.get("tag") in rule["inboundTag"])}
        if len(groups) > 1:
            raise ValueError("Multiple profile pools on one inbound are unsupported")
        group = next(iter(groups), None)
        proxies, targets = {}, {}
        first_target = None
        for index, outbound in enumerate(profile["outbounds"], 1):
            tag = outbound.get("tag", "")
            protocol = outbound["protocol"]
            if not isinstance(tag, str) or not tag or tag in targets:
                raise ValueError("Invalid or duplicate profile outbound tag")
            if protocol == "vless":
                target = f"PROFILE-OUT-{index}"
                proxies[tag] = xray_vless(outbound, target, "mihomo")
            elif protocol == "freedom" and not (set(outbound.get("settings", {})) - {"domainStrategy", "targetStrategy"}):
                target = "DIRECT"
            elif protocol == "blackhole" and outbound.get("settings", {}).get("response", {}).get("type") in (None, "none"):
                target = "REJECT"
            elif protocol == "dns":
                # Xray's DNS outbound serves an inbound that the private
                # Mihomo instance handles through its DNS listener instead.
                continue
            else:
                from vpn_xray_outbound import parse_mihomo_outbound

                target = f"PROFILE-OUT-{index}"
                proxies[tag] = parse_mihomo_outbound(outbound, target)
            targets[tag] = target
            if first_target is None:
                first_target = target
        if not proxies:
            raise ValueError("Profile has no compatible VPN outbounds")
        alternatives = {}
        if least_load:
            policy, alternatives = _profile_pools(profile, least_load, group, proxies, targets)
        else:
            first = next(iter(proxies))
            policy = {"balancer_tag": "", "candidate_tags": [first], "observe_tags": [],
                      "fallback_tag": first, "probe": {}}
        rules = _route_rules(routing, targets, policy["balancer_tag"], inbound.get("tag"))
        dns_source = profile.get("dns", {})
        dns_tag = dns_source.get("tag")
        dns_rule = next((rule for rule in routing.get("rules", [])
                         if dns_tag and dns_tag in rule.get("inboundTag", [])), None)
        dns_target = None
        if dns_rule is not None:
            if dns_rule.get("outboundTag"):
                dns_target = targets.get(dns_rule["outboundTag"], "REJECT")
            elif policy["balancer_tag"] and dns_rule.get("balancerTag") == policy["balancer_tag"]:
                dns_target = POOL
            else:
                dns_target = "REJECT"
        dns, hosts = _dns_config(dns_source, dns_target)
        bittorrent_positions = [index for index, rule in enumerate(rules) if rule == BITTORRENT_RULE]
        result = {
            "policy": policy, "proxies": proxies, "rules": [rule for rule in rules if rule != BITTORRENT_RULE],
            "dns": dns, "hosts": hosts,
            "sniffer": _sniffer(inbound), "default_target": first_target,
            "fallback_target": targets.get(policy["fallback_tag"], first_target),
            "omitted_rules": ["bittorrent"] if bittorrent_positions else [],
        }
        if bittorrent_positions:
            result["bittorrent_positions"] = bittorrent_positions
        if alternatives:
            result["pool_groups"] = alternatives
        return result
    except (AttributeError, KeyError, TypeError, OverflowError) as error:
        raise ValueError("Invalid provider profile") from error
