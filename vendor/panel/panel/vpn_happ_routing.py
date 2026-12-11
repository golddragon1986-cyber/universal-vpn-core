"""Lower a subscription's Happ routing profile into the existing Mihomo model."""

from copy import deepcopy
from ipaddress import ip_address, ip_network
import re
from urllib.parse import urlsplit

from vpn_profile_config import POOL, _atom, _dns_config, _domain, _route_rules
from vpn_profile_inspection import source_policy_snapshot


_ACTIONS = {"block": "REJECT", "proxy": POOL, "direct": "DIRECT"}
_LISTS = {action: (action.title() + "Sites", action.title() + "Ip") for action in _ACTIONS}
PROFILE_FIELDS = frozenset({"Name", "GlobalProxy", "RouteOrder", "DomainStrategy", "FakeDNS", "UseChunkFiles",
                            "Geoipurl", "Geositeurl", "LastUpdated", "DnsHosts"}
                           | {key for keys in _LISTS.values() for key in keys}
                           | {prefix + suffix for prefix in ("Remote", "Domestic")
                              for suffix in ("DNSType", "DNSDomain", "DNSIP", "Dns")})
_GEOIP = "GeoIP.dat"
_GEOSITE = "GeoSite.dat"
_GEO_RELEASE = "https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/"
_ENDPOINT = "proxy"
_OUTBOUND = "PROFILE-OUT-1"
_DNS_DEFAULTS = {"Remote": ("https://cloudflare-dns.com/dns-query", "1.1.1.1"),
                 "Domestic": ("https://dns.google/dns-query", "8.8.8.8")}


def _flag(profile, key, *, default=False):
    value = profile.get(key, default)
    if isinstance(value, bool):
        return value
    if isinstance(value, str) and value.lower() in {"true", "false"}:
        return value.lower() == "true"
    raise ValueError(f"Некорректный параметр Happ {key}.")


def _list(profile, key):
    values = profile.get(key, [])
    if not isinstance(values, list) or len(values) > 400:
        raise ValueError(f"Некорректный список Happ {key}.")
    return [_atom(value) for value in values]


def _destination_ip(value):
    if value.startswith("geoip:"):
        if not re.fullmatch(r"[A-Za-z0-9_-]+", value[6:]):
            raise ValueError("Неподдерживаемое условие GeoIP профиля Happ.")
        return value
    network = ip_network(value, strict=False)
    return str(network) if network.version == 4 else None


def _order(profile):
    raw_order = profile.get("RouteOrder", "block-direct-proxy")
    order = raw_order.lower().replace("_", "-").split("-") if isinstance(raw_order, str) else ()
    if len(order) != 3 or set(order) != _ACTIONS.keys():
        raise ValueError("Некорректный порядок маршрутов профиля Happ.")
    return order


def _routing(profile):
    if not isinstance(profile, dict) or set(profile) - PROFILE_FIELDS:
        raise ValueError("Профиль Happ содержит неподдерживаемые параметры.")
    if _flag(profile, "FakeDNS"):
        raise ValueError("FakeDNS профиля Happ не поддерживается для маршрутизации Mihomo.")
    strategy = profile.get("DomainStrategy", "IPIfNonMatch")
    if strategy not in ("AsIs", "IPIfNonMatch", "IPOnDemand"):
        raise ValueError("Неподдерживаемая стратегия разрешения адресов Happ.")

    rules = []
    for action in _order(profile):
        site_key, ip_key = _LISTS[action]
        for value in _list(profile, site_key):
            _domain(value)
            rules.append({"domain": [value], "outboundTag": action})
        for value in _list(profile, ip_key):
            if network := _destination_ip(value):
                rules.append({"ip": [network], "outboundTag": action})
    return {"domainStrategy": strategy, "rules": rules}


def profile_snapshot(profile):
    """Return the standard inspection shape without credentials or network access."""
    if not isinstance(profile, dict):
        return {"rules": [], "assets": []}
    try:
        order = _order(profile)
    except ValueError:
        order = _ACTIONS
    rules = []
    for action in order:
        for field, key in zip(("domain", "ip"), _LISTS[action]):
            values = profile.get(key)
            if not isinstance(values, list):
                continue
            valid = [item for item in values[:400] if isinstance(item, str) and len(item) <= 1024
                     and not any(ord(char) < 32 for char in item)]
            rules.extend({field: [item], "outboundTag": action} for item in valid)
    return source_policy_snapshot({"routing": {"rules": rules}})


def geo_sources(profile, assets, *, explicit_only=False):
    from vpn_profile_runtime import _geo_urls

    result = {}
    revision = str(profile.get("LastUpdated", ""))
    for field, asset in (("Geoipurl", _GEOIP), ("Geositeurl", _GEOSITE)):
        if asset not in assets:
            continue
        source_url = profile.get(field)
        if not source_url:
            if explicit_only:
                continue
            source_url = _GEO_RELEASE + asset.lower()
        if source_url in _geo_urls(asset):
            continue
        if (not isinstance(source_url, str) or len(source_url) > 4096
                or any(ord(char) <= 32 or ord(char) == 127 for char in source_url)):
            raise ValueError(f"Некорректный источник {asset} профиля Happ.")
        target = urlsplit(source_url)
        if (target.scheme != "https" or not target.hostname or target.username is not None
                or target.port == 0 or target.fragment):
            raise ValueError(f"Для {asset} профиля Happ требуется URL HTTPS.")
        if revision and not re.fullmatch(r"[0-9]{1,14}", revision):
            raise ValueError(f"Некорректная версия {asset} профиля Happ.")
        result[asset] = {"url": source_url, "revision": revision}
    return result


def _dns_endpoint(profile, prefix):
    default_url, default_ip = _DNS_DEFAULTS[prefix]
    legacy = profile.get(prefix + "Dns", "")
    kind = profile.get(prefix + "DNSType") or ("DoU" if legacy else "DoH")
    raw_ip = profile.get(prefix + "DNSIP") or legacy
    if not isinstance(raw_ip, str):
        raise ValueError("Некорректный IP-адрес DNS профиля Happ.")
    url, hostname = None, None
    if kind == "DoH":
        url = _atom(profile.get(prefix + "DNSDomain") or default_url)
        if "#" in url or any(ord(char) <= 32 or ord(char) == 127 for char in url):
            raise ValueError("Некорректный адрес DoH профиля Happ.")
        endpoint = urlsplit(url)
        if endpoint.scheme != "https" or not endpoint.hostname or endpoint.username is not None:
            raise ValueError("Некорректный адрес DoH профиля Happ.")
        if endpoint.port == 0:
            raise ValueError("Некорректный порт DNS профиля Happ.")
        try:
            literal = ip_address(endpoint.hostname)
        except ValueError:
            hostname = endpoint.hostname
            if not raw_ip and hostname != urlsplit(default_url).hostname:
                raise ValueError("Укажите IPv4 для нестандартного DoH профиля Happ.")
        else:
            if raw_ip and ip_address(raw_ip) != literal:
                raise ValueError("Адрес DoH и IP профиля Happ различаются.")
            raw_ip = str(literal)
    elif kind != "DoU":
        raise ValueError("Транспорт DNS профиля Happ не поддерживается.")
    raw_ip = raw_ip or default_ip
    address = ip_address(raw_ip)
    if address.version != 4 or not address.is_global or address.is_multicast:
        raise ValueError("Для DNS профиля Happ требуется публичный адрес IPv4.")
    return url or str(address), hostname, str(address)


def _hosts(profile):
    values = profile.get("DnsHosts", {})
    if not isinstance(values, dict) or len(values) > 400:
        raise ValueError("Некорректный список DNS hosts профиля Happ.")
    hosts = {}
    for name, value in values.items():
        raw = value if isinstance(value, list) else [value]
        if len(raw) > 32:
            raise ValueError("Слишком много адресов DNS hosts профиля Happ.")
        addresses = [ip_address(_atom(address)) for address in raw]
        ipv4 = [str(address) for address in addresses if address.version == 4]
        if ipv4:
            hosts[_atom(name)] = ipv4 if isinstance(value, list) else ipv4[0]
    return hosts


def _dns(profile, routing, global_proxy):
    remote, remote_host, remote_ip = _dns_endpoint(profile, "Remote")
    domestic, domestic_host, domestic_ip = _dns_endpoint(profile, "Domestic")
    dns, hosts = _dns_config({"servers": [domestic], "hosts": _hosts(profile), "queryStrategy": "UseIPv4"}, None)
    for name, addr in ((remote_host, remote_ip), (domestic_host, domestic_ip)):
        if name:
            recorded = hosts.get(name)
            if recorded is not None and recorded not in (addr, [addr]):
                raise ValueError("DNS hosts и IP резолвера профиля Happ различаются.")
            hosts[name] = addr
    remote += "#" + POOL
    dns.update({"enhanced-mode": "redir-host", "nameserver": [remote if global_proxy else domestic],
                "proxy-server-nameserver": [domestic],
                "default-nameserver": [domestic_ip], "direct-nameserver": [domestic],
                "direct-nameserver-follow-policy": True})

    policies = {}
    earlier_suffixes = set()
    for rule in routing["rules"]:
        if "domain" not in rule:
            continue
        kind, value = _domain(rule["domain"][0])
        key = {"DOMAIN": "", "DOMAIN-SUFFIX": "+.", "GEOSITE": "geosite:"}.get(kind)
        if key is None:
            raise ValueError("Ключевое слово или регулярное выражение Happ нельзя точно перенести в DNS-политику Mihomo.")
        value = value.lower().rstrip(".")
        if kind != "GEOSITE" and any(value == prior or value.endswith("." + prior) for prior in earlier_suffixes):
            continue
        key += value
        if key in policies:
            continue
        if kind == "DOMAIN-SUFFIX":
            earlier_suffixes.add(value)
        action = rule["outboundTag"]
        policies[key] = ["rcode://name_error" if action == "block" else remote if action == "proxy" else domestic]
    if policies:
        dns["nameserver-policy"] = policies
    return dns, hosts


def compile_happ_profile(profile, proxy):
    """Compile the profile for a single already normalized Mihomo endpoint."""
    routing = _routing(profile)
    snapshot = source_policy_snapshot({"routing": routing})
    sources = geo_sources(profile, snapshot["assets"])
    global_proxy = _flag(profile, "GlobalProxy", default=True)
    if routing["domainStrategy"] == "IPIfNonMatch":
        rules = _route_rules({**routing, "domainStrategy": "AsIs"}, _ACTIONS, None, None)
        # A DNS retry can change an IP match, while independent domain matches have already failed.
        ip_rules = [rule for rule in routing["rules"] if "ip" in rule]
        rules.extend(_route_rules({"domainStrategy": "IPOnDemand", "rules": ip_rules}, _ACTIONS, None, None))
    else:
        rules = _route_rules(routing, _ACTIONS, None, None)
    dns, hosts = _dns(profile, routing, global_proxy)
    policy = {"candidate_tags": [_ENDPOINT], "observe_tags": [], "fallback_tag": _ENDPOINT, "probe": {}}
    return {"policy": policy, "proxies": {_ENDPOINT: {**deepcopy(proxy), "name": _OUTBOUND}},
            "rules": rules, "default_target": POOL if global_proxy else "DIRECT", "fallback_target": _OUTBOUND,
            "dns": dns, "hosts": hosts, "sniffer": {}, "omitted_rules": [], "geo_sources": sources,
            "ordered_dns_policy": True}
