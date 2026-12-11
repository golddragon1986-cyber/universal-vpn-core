"""Run translated subscription profiles in isolated local Mihomo instances."""

import atexit
from collections import Counter, deque
from collections.abc import Iterator
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from copy import deepcopy
from dataclasses import dataclass, field
from functools import lru_cache
import hashlib
import http.client
import json
import logging
import os
from pathlib import Path
import random
import re
import shutil
import signal
import socket
import stat
import subprocess
import tempfile
import threading
import time
from urllib.parse import quote, urlencode
from urllib.request import urlopen

from vpn_profile_config import BITTORRENT_RULE, DNS_FAILURE, DNS_INHERIT, DNS_REJECT, profile_default_target
from vpn_profile_policy import rank_outbounds


ROOT = Path("/etc/mihomo/profile-runtime")
PORTS = range(18600, 18900)
POOL_GROUP = "PROFILE-POOL"
POOL_PROVIDER = "profile-pool"
DNS_GROUP_LISTENER_PREFIX = "dns-group-"
# Keep these below the dynamic DNS diagnostic listeners, which start at 12000.
_DIRECT_DNS_OFFSET = -7200
PROFILE_DNS_PORTS = range(PORTS.start - 8400, PORTS.stop - 8400)
_PRIORITY_OFFSETS = {POOL_GROUP: -6900}
_LOCK = threading.RLock()
_GEO_LOCK = threading.Lock()
_MANUAL_SLOT = threading.Condition()
_MANUAL_TEMPORARY = Counter()
_INSTANCES = {}
_DNS_INSTANCES = {}
_MANUAL_CHECKS = Counter()
_SUPERVISOR = None
_LOG = logging.getLogger(__name__)
_ERRORS = (OSError, ValueError, http.client.HTTPException, subprocess.SubprocessError)
_GEO_RELEASE = "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/"
_GEO_MIRROR = "https://cdn.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/"
_GEO_MAX_BYTES = 128 * 1024 * 1024
_GEO_SITE = "GeoSite.dat"
_GEO_IP = "GeoIP.dat"
_CORE_MEMORY = {"GOMEMLIMIT": "64MiB", "GOGC": "50"}


def _geo_assets(model):
    assets = set()
    for rule in model.get("rules", ()):
        if re.search(r"(?:^|[,(])(?:SRC-)?GEOIP,", rule, re.IGNORECASE):
            assets.add(_GEO_IP)
        if re.search(r"(?:^|[,(])GEOSITE,", rule, re.IGNORECASE):
            assets.add(_GEO_SITE)
    dns = model.get("dns") or {}
    sniffer = model.get("sniffer") or {}
    domains = [*dns.get("nameserver-policy", {}), *dns.get("proxy-server-nameserver-policy", {}),
               *sniffer.get("force-domain", []), *sniffer.get("skip-domain", [])]
    domains.extend(zone for group in model.get("dns_groups", ()) if group["enabled"] for zone in group["zones"])
    if any(domain.lower().startswith("geosite:") for domain in domains):
        assets.add(_GEO_SITE)
    return assets


def _geo_urls(filename):
    return tuple(base + filename.lower() for base in (_GEO_RELEASE, _GEO_MIRROR))


def _cached_geo_asset(filename):
    paths = (ROOT.parent / filename, ROOT.parent / filename.lower(), ROOT / "geodata" / filename)
    for path in paths:
        try:
            info = path.stat()
        except OSError:
            continue
        if stat.S_ISREG(info.st_mode) and info.st_size:
            return path, info.st_size
    return None, None


def geo_asset_details(model, requested=()):
    """Report the configured download sources and current cache without any writes."""
    used = _geo_assets(model)
    filenames = used | (set(requested) & {_GEO_IP, _GEO_SITE})
    details = []
    for name in sorted(filenames):
        if source := model.get("geo_sources", {}).get(name):
            cached = _provider_geo_path(source, name)
            details.append({"name": name, "url": source["url"], "mirror": None,
                            "size": cached.stat().st_size if cached.is_file() else None, "used": name in used})
            continue
        url, mirror = _geo_urls(name)
        _, size = _cached_geo_asset(name)
        details.append({"name": name, "url": url, "mirror": mirror, "size": size, "used": name in used})
    return details


def _download_geo(path):
    fd, temporary = tempfile.mkstemp(prefix=".geo-", dir=path.parent)
    os.close(fd)
    try:
        last_error = None
        for url in _geo_urls(path.name):
            try:
                with urlopen(url, timeout=20) as source, open(temporary, "wb") as stream:
                    written = 0
                    while block := source.read(1024 * 1024):
                        written += len(block)
                        if written > _GEO_MAX_BYTES:
                            raise ValueError("Файл GeoDAT профиля Mihomo превышает допустимый размер.")
                        stream.write(block)
                    if not written:
                        raise ValueError("Источник GeoDAT профиля Mihomo вернул пустой файл.")
            except (OSError, ValueError, http.client.HTTPException) as error:
                last_error = error
                continue
            os.replace(temporary, path)
            return
        raise ValueError("Не удалось загрузить GeoDAT для профиля Mihomo.") from last_error
    finally:
        Path(temporary).unlink(missing_ok=True)


def _provider_geo_path(source, filename):
    return ROOT / "geodata" / _digest(source["url"].encode()) / filename


def _saved_geo_revision(path):
    try:
        return int(path.with_suffix(".revision").read_text(encoding="ascii"))
    except (OSError, ValueError):
        return -1


def _geoip_records(category):
    from geodata_search import category_records, decode_rule

    for record in category_records(category, allow_reverse=False):
        kind, value = decode_rule(record)
        if kind == "networks":
            yield value
        elif kind != "ipv6":
            raise ValueError("Категория GeoIP содержит записи другого типа.")


@lru_cache(maxsize=32)
def _cached_geoip_span(path, stamp, category):
    from profile_geosite import _stamp
    from vpn_happ_geoip import _category_streams

    with path.open("rb") as stream:
        if _stamp(os.fstat(stream.fileno())) != stamp:
            raise ValueError("Файл GeoIP изменился. Повторите запрос.")
        _, block = next(_category_streams(stream, {category}, stamp[2]))
        offset, size = stream.tell(), block.remaining
        # An inverted category can be marked after its last CIDR. Validate the
        # full block before exposing even the first network to the caller.
        block.deadline = time.monotonic() + 8
        for _ in _geoip_records(block):
            pass
        return offset, size


def _stream_geoip_networks(path, stamp, offset, size):
    from geodata_search import LimitedStream
    from profile_geosite import _stamp

    with path.open("rb") as stream:
        if _stamp(os.fstat(stream.fileno())) != stamp:
            raise ValueError("Файл GeoIP изменился. Повторите запрос.")
        stream.seek(offset)
        yield from _geoip_records(LimitedStream(stream, size, time.monotonic() + 8))


def cached_geoip_networks(category, *, geo_sources=None) -> Iterator[str]:
    """Stream IPv4 CIDRs from an already cached GeoIP category."""
    from profile_geosite import _stamp

    category = category.strip().lower() if isinstance(category, str) else ""
    if not re.fullmatch(r"[a-z0-9_-]{1,256}", category):
        raise ValueError("Укажите точное имя категории GeoIP без инверсии.")
    sources = geo_sources or {}
    if _GEO_IP in sources:
        source = sources[_GEO_IP]
        if not isinstance(source, dict) or not source.get("url"):
            raise ValueError("Не задан источник GeoIP для этого профиля.")
        path = _provider_geo_path(source, _GEO_IP)
        if not path.is_file() or _saved_geo_revision(path) < int(source.get("revision") or 0):
            raise ValueError("Локальная копия GeoIP для этого профиля отсутствует или устарела. Обновите профиль.")
    else:
        path, _ = _cached_geo_asset(_GEO_IP)
        if path is None:
            raise ValueError("Локальный файл GeoIP.dat отсутствует. Обновите GeoDAT.")
    info = path.stat()
    if not stat.S_ISREG(info.st_mode) or not info.st_size:
        raise ValueError("Локальный файл GeoIP.dat пуст или недоступен. Обновите GeoDAT.")
    stamp = _stamp(info)
    offset, size = _cached_geoip_span(path, stamp, category)
    return _stream_geoip_networks(path, stamp, offset, size)


def _provider_geo_asset(source, filename):
    import ssl
    from urllib.parse import urljoin
    from geodata_domains import read_varint
    from vpn_subscriptions import fetch_subscription_response, subscription_target

    path = _provider_geo_path(source, filename)
    version = path.with_suffix(".revision")
    revision = int(source.get("revision") or 0)
    if path.is_file() and _saved_geo_revision(path) >= revision:
        return path
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    url = source["url"]
    context = ssl.create_default_context()
    fd, temporary = tempfile.mkstemp(prefix=".geo-", dir=path.parent)
    try:
        with os.fdopen(fd, "wb") as stream:
            for _ in range(6):
                target, port, addresses = subscription_target(url)
                status, location, *_ = fetch_subscription_response(
                    target, port, addresses, {"User-Agent": "UvpnC/GeoDAT"}, context,
                    sink=stream, max_bytes=_GEO_MAX_BYTES,
                )
                if status == 200 and stream.tell():
                    break
                if status not in (301, 302, 303, 307, 308) or not location:
                    raise ValueError("Источник GeoDAT профиля Happ не вернул файл.")
                url = urljoin(url, location)
            else:
                raise ValueError("Слишком много перенаправлений GeoDAT профиля Happ.")
        with open(temporary, "rb") as stream:
            size = os.fstat(stream.fileno()).st_size
            while stream.tell() < size:
                tag, _ = read_varint(stream)
                length, _ = read_varint(stream)
                start = stream.tell()
                if tag != 10 or not 1 <= length <= size - start:
                    raise ValueError("Источник GeoDAT профиля Happ вернул неверный формат.")
                stream.seek(start + length)
        os.replace(temporary, path)
        _write(version, str(revision).encode("ascii"))
        return path
    finally:
        Path(temporary).unlink(missing_ok=True)


def _geo_asset(filename, sources=None):
    with _GEO_LOCK:
        if sources and filename in sources:
            return _provider_geo_asset(sources[filename], filename)
        found, _ = _cached_geo_asset(filename)
        if found is not None:
            return found
        cache = ROOT / "geodata"
        cache.mkdir(mode=0o700, parents=True, exist_ok=True)
        found = cache / filename
        _download_geo(found)
        return found


def _priority_ports(port):
    return {target: port + offset for target, offset in _PRIORITY_OFFSETS.items()}


def _profile_ports(port):
    return (port, port + _DIRECT_DNS_OFFSET, _group_dns_port(port), *_priority_ports(port).values())


def _group_dns_port(port):
    return PROFILE_DNS_PORTS.start + port - PORTS.start


def _available_ports(ports):
    for port in ports:
        for transport in (socket.SOCK_STREAM, socket.SOCK_DGRAM):
            with socket.socket(socket.AF_INET, transport) as probe:
                try:
                    probe.bind(("127.0.0.1", port))
                except OSError:
                    return False
    return True


def profile_proxy(name, nodes):
    """Reserve a stable local SOCKS5 identity for an existing or new profile."""
    existing = None
    used = set()
    for node in nodes:
        proxy = node.get("proxy", {})
        port = proxy.get("port")
        if proxy.get("server") not in ("127.0.0.1", "::1", "localhost") or not isinstance(port, int):
            continue
        if port in PORTS and proxy.get("name") == name and node.get("provider_profile"):
            existing = port
        else:
            used.add(port)
            if port in PORTS and node.get("provider_profile"):
                used.update(_profile_ports(port))
    if existing is not None and used.isdisjoint(_profile_ports(existing)):
        port = existing
    else:
        port = next((candidate for candidate in PORTS
                     if used.isdisjoint(_profile_ports(candidate))
                     and _available_ports(_profile_ports(candidate))), None)
    if port is None:
        raise ValueError("Нет свободных портов профилей Mihomo.")
    return {"name": name, "type": "socks5", "server": "127.0.0.1", "port": port, "udp": True}


def _with_balance_strategy(node, model, db=None):
    strategy = node.get("provider_balance_strategy", "provider")
    if not model or (strategy == "provider" and not node.get("provider_pool_settings")):
        return model
    if strategy == "provider":
        from profile_pool_settings import effective, selected_model, with_sources

        settings = node["provider_pool_settings"]
        model = selected_model(model, settings)
        if settings.get("sources"):
            if db is None:
                from proxy_manager import read
                db = read()
            model = with_sources(model, "pool-" + node["proxy"]["name"], settings["sources"], db)
        policy = effective(model, settings)
        if settings.get("flow") and settings.get("group") == policy.get("balancer_tag"):
            policy = {**policy, "task_flow": settings["flow"]}
        if policy is model["policy"]:
            return model
        fallback = "REJECT" if policy.get("reject_fallback") else model.get("fallback_target", "REJECT")
        return {**model, "policy": policy, "fallback_target": fallback}
    policy = model["policy"]
    # A subscription update may replace a pool with a single endpoint.
    if not policy.get("balancer_tag") or len(policy["candidate_tags"]) < 2:
        return model
    from vpn_balancers import STRATEGIES

    if not isinstance(strategy, str) or strategy not in STRATEGIES:
        raise ValueError("Проверьте стратегию и состав балансировщика.")
    return {**model, "balance_strategy": strategy}


def profile_model(node, *, db=None):
    from vpn_provider_scenario import effective_model

    return _with_balance_strategy(node, effective_model(node), db)


def connection_model(node, *, db=None):
    source = node.get("provider_profile")
    if not source:
        return None
    return _with_balance_strategy(node, {
        "policy": source["policy"], "proxies": source["proxies"],
        **({"pool_groups": source["pool_groups"]} if source.get("pool_groups") else {}),
        "fallback_target": source.get("fallback_target", "REJECT"), "default_target": POOL_GROUP,
    }, db)


def profile_direct_dns(node):
    """Use the profile DNS for native egress without relaying the TCP stream."""
    model = profile_model(node) or {}
    dns = model.get("dns") or {}
    if "dns_groups" in model and dns.get("enable"):
        return f'tcp://127.0.0.1:{_group_dns_port(node["proxy"]["port"])}'
    return f'udp://127.0.0.1:{node["proxy"]["port"] + _DIRECT_DNS_OFFSET}' if dns.get("enable") else None


def dns_group_target(model, route):
    if route == DNS_INHERIT:
        route = profile_default_target(model)
    if route.startswith("outbound:"):
        route = model.get("proxies", {}).get(route.removeprefix("outbound:"), {}).get("name")
    return route


def group_dns_profile(port):
    instance = _DNS_INSTANCES.get(port)
    if instance is None or instance.stopped.is_set() or instance.process.poll() is not None:
        return None
    return instance


@lru_cache(maxsize=24)
def _dns_geosite_span(path, stamp, category):
    from profile_geosite import _stamp
    from vpn_happ_geoip import _category_streams

    with path.open("rb") as stream:
        if _stamp(os.fstat(stream.fileno())) != stamp:
            raise OSError("GeoSite data changed")
        _, block = next(_category_streams(stream, {category}, stamp[2]))
        return stream.tell(), block.remaining


@lru_cache(maxsize=512)
def _match_dns_geosite(path, stamp, selector, name):
    from geodata_search import LimitedStream, category_records
    from profile_geosite import _domain, _selector, _stamp

    category, attributes = _selector(selector)
    offset, size = _dns_geosite_span(path, stamp, category)
    with path.open("rb") as stream:
        if _stamp(os.fstat(stream.fileno())) != stamp:
            raise OSError("GeoSite data changed")
        stream.seek(offset)
        records = LimitedStream(stream, size, time.monotonic() + 0.75)
        for record in category_records(records):
            kind, value, actual = _domain(record, bool(attributes))
            if not attributes.issubset(actual):
                continue
            value = value.lower() if kind != 1 else value
            if name == value or (kind == 2 and name.endswith("." + value)) or (kind == 0 and value in name):
                return True
            if kind == 1 and re.search(value, name):
                return True
    return False


def match_profile_dns_geosite(instance, category, name):
    if instance.dns_geosite is None:
        raise ValueError("Нет локального файла GeoSite для группы DNS.")
    try:
        return _match_dns_geosite(*instance.dns_geosite, category, name)
    except re.error as error:
        raise ValueError("Некорректное условие GeoSite в DNS профиля.") from error


def _dns_group_listeners(model):
    candidates = {proxy["name"] for proxy in model.get("proxies", {}).values()} | {POOL_GROUP}
    targets = {dns_group_target(model, group["route"]) for group in model.get("dns_groups", ()) if group["enabled"]}
    listeners = []
    ports = set()
    for target in sorted(targets & candidates):
        while True:
            with socket.socket() as test:
                test.bind(("127.0.0.1", 0))
                port = test.getsockname()[1]
                if port not in ports:
                    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp:
                        try:
                            udp.bind(("127.0.0.1", port))
                        except OSError:
                            continue
                    ports.add(port)
                    break
        listeners.append({"name": DNS_GROUP_LISTENER_PREFIX + str(port), "type": "socks", "listen": "127.0.0.1",
                          "port": port, "proxy": target, "udp": True})
    return listeners


def priority_proxy(node, target):
    """Return a main-core outbound that selects one target without re-running provider rules."""
    proxy = node["proxy"]
    name = "PROFILE-PRIORITY-" + _digest(proxy["name"].encode()) + "-" + target
    if target in _PRIORITY_OFFSETS:
        port = _priority_ports(proxy["port"])[target]
        return {"name": name, "type": "socks5", "server": "127.0.0.1", "port": port, "udp": True}
    for outbound in profile_model(node).get("proxies", {}).values():
        if outbound["name"] == target:
            return {**deepcopy(outbound), "name": name}
    raise ValueError("Целевой канал профиля Mihomo недоступен.")


def _bytes(value):
    return (json.dumps(value, ensure_ascii=False, sort_keys=True) + "\n").encode()


def _write(path, data):
    # These are service runtime files and must never enter a configuration draft.
    fd, temporary = tempfile.mkstemp(prefix=".runtime-", dir=path.parent)
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(data)
        os.replace(temporary, path)
    finally:
        Path(temporary).unlink(missing_ok=True)


def _digest(text):
    return hashlib.sha256(text).hexdigest()[:16]


def _binary():
    if Path("/mihomo").is_file():
        return "/mihomo"
    executable = shutil.which("mihomo")
    if not executable:
        raise ValueError("Mihomo не установлен.")
    return executable


@lru_cache(maxsize=4)
def _bittorrent_capability(executable, _signature):
    result = subprocess.run([executable, "-v"], capture_output=True, text=True, timeout=5)
    return result.returncode == 0 and "uvpnc-bittorrent" in result.stdout + result.stderr


def _use_bittorrent(model):
    if not model.get("bittorrent_positions"):
        return False
    try:
        executable = _binary()
        info = os.stat(executable)
        signature = (info.st_dev, info.st_ino, info.st_mtime_ns, info.st_ctime_ns, info.st_size)
        return _bittorrent_capability(executable, signature)
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return False


def _pool(model, selection):
    policy = model["policy"]
    fallback = model.get("fallback_target", "REJECT")
    if not selection:
        selection = (policy["fallback_tag"],)
    proxies = []
    for tag in selection:
        entry = model["proxies"].get(tag)
        if entry is None:
            entry = next((proxy for proxy in model["proxies"].values() if proxy["name"] == fallback), None)
            if entry is None:
                entry = {"type": "direct" if fallback == "DIRECT" else "reject"}
        proxies.append({**entry, "name": "PROFILE-PICK-" + _digest(tag.encode())})
    return {"proxies": proxies}


def profile_rules(model, *, bittorrent=None):
    rules = list(model.get("rules", ()))
    enabled = _use_bittorrent(model) if bittorrent is None else bittorrent
    if enabled:
        for index in model.get("bittorrent_positions", ()):
            rules.insert(index, BITTORRENT_RULE)
    default = model.get("default_target")
    if default and (not rules or not rules[-1].startswith("MATCH,")):
        rules.append("MATCH," + default)
    return rules


def profile_omitted_rules(model, *, bittorrent=None):
    omitted = list(model.get("omitted_rules", ()))
    enabled = _use_bittorrent(model) if bittorrent is None else bittorrent
    if enabled and model.get("bittorrent_positions"):
        return [rule for rule in omitted if rule != "bittorrent"]
    return omitted


def running_profile_rules(node):
    """Return rules from the running generation when the route has started."""
    instance = _INSTANCES.get(node.get("proxy", {}).get("name"))
    if instance is not None and "rules" in instance.model and instance.process.poll() is None:
        model, bittorrent = instance.model, instance.bittorrent
    else:
        model = profile_model(node) or {}
        bittorrent = _use_bittorrent(model)
    return profile_rules(model, bittorrent=bittorrent), profile_omitted_rules(model, bittorrent=bittorrent)


def _profile_dns_config(model):
    dns = dict(model["dns"])
    vpn_routes = {POOL_GROUP, *(proxy["name"] for proxy in model.get("proxies", {}).values())}
    fallback = profile_default_target(model)
    needs_bootstrap = False

    def resolve(value):
        nonlocal needs_bootstrap
        address, separator, route = value.partition("#")
        if not separator:
            return value
        if route == DNS_INHERIT:
            route = fallback
        if route == "DIRECT":
            return address
        if route == "REJECT":
            return DNS_REJECT
        # A system resolver has no concrete address to send through the VPN.
        if route not in vpn_routes or address in {"system", "system://"}:
            return DNS_FAILURE
        needs_bootstrap = True
        return address + "#" + route

    def resolve_servers(servers):
        return resolve(servers) if isinstance(servers, str) else [resolve(value) for value in servers]

    for field in ("nameserver", "fallback", "direct-nameserver"):
        if field in dns:
            dns[field] = resolve_servers(dns[field])
    if "nameserver-policy" in dns:
        dns["nameserver-policy"] = {match: resolve_servers(values)
                                    for match, values in dns["nameserver-policy"].items()}
    if needs_bootstrap and not dns.get("proxy-server-nameserver"):
        # The outbound's own hostname must resolve before DNS can use it.
        dns["proxy-server-nameserver"] = ["system"]
    return dns


def _native_pool(model):
    """Keep the original named outbounds available to explicit rules and DNS."""
    strategy = model["balance_strategy"]
    policy = model["policy"]
    probe = policy["probe"]
    try:
        names = [model["proxies"][tag]["name"] for tag in policy["candidate_tags"]]
    except KeyError as error:
        raise ValueError("Проверьте стратегию и состав балансировщика.") from error
    group = {
        "name": POOL_GROUP, "proxies": names, "url": probe["url"], "lazy": False,
        "interval": max(10, round(probe["interval_seconds"])),
        "timeout": min(60_000, max(1, round(1000 * probe["timeout_seconds"]))),
    }
    if strategy in ("url-test", "fallback"):
        group["type"] = strategy
    else:
        group.update(type="load-balance", strategy=strategy)
    return group


def _config(model, proxy, home, *, bittorrent=None):
    enabled = _use_bittorrent(model) if bittorrent is None else bittorrent
    cfg = {
        "external-controller-unix": str(home / "controller.sock"),
        "allow-lan": False,
        "bind-address": "127.0.0.1",
        "mode": "rule",
        "log-level": "warning",
        "unified-delay": False,
        "geo-auto-update": False,
        "profile": {"store-selected": False, "store-fake-ip": False},
        "proxies": list(model["proxies"].values()),
        "proxy-providers": {POOL_PROVIDER: {
            "type": "file", "path": "./pool.json", "health-check": {"enable": False},
        }},
        "proxy-groups": [{
            "name": POOL_GROUP, "type": "load-balance",
            "strategy": "round-robin", "use": [POOL_PROVIDER],
        }],
        "listeners": [
            {"name": "priority-" + target.lower(), "type": "socks", "listen": "127.0.0.1",
             "port": port, "udp": True, "proxy": target}
            for target, port in _priority_ports(proxy["port"]).items()
        ] + [
            {"name": "profile-connection", "type": "socks", "listen": "127.0.0.1",
             "port": proxy["port"], "udp": True, "proxy": POOL_GROUP}
        ] + _dns_group_listeners(model),
        "rules": profile_rules(model, bittorrent=enabled),
    }
    if model.get("balance_strategy"):
        del cfg["proxy-providers"]
        cfg["proxy-groups"] = [_native_pool(model)]
    for key in ("hosts", "sniffer", "geodata-mode"):
        if model.get(key) is not None:
            cfg[key] = model[key]
    if model.get("dns") is not None:
        cfg["dns"] = _profile_dns_config(model)
    if cfg.get("dns", {}).get("enable"):
        cfg["dns"] = {**cfg["dns"], "listen": f'127.0.0.1:{proxy["port"] + _DIRECT_DNS_OFFSET}'}
    if enabled:
        cfg["sniffer"] = {**cfg.get("sniffer", {}), "bittorrent": True}
    if _GEO_IP in _geo_assets(model):
        cfg["geodata-mode"] = True
    return cfg


def compile_geosite(rules, dns=None, sniffer=None, *, home=None, geo_sources=None):
    from profile_geosite_rules import collect, convert

    selectors = collect(rules, dns, sniffer)
    if not selectors:
        return rules, dns, sniffer, {}

    from profile_geosite import export

    source = _geo_asset(_GEO_SITE, geo_sources) if geo_sources else _geo_asset(_GEO_SITE)
    sources = export(selectors, source=source, directory=ROOT / "geosite-mrs", binary=_binary())
    rules, dns, sniffer, providers = convert(rules, dns, sniffer, providers_by_selector=sources)
    if home is not None:
        # Mihomo requires a rule provider's path to be inside its config home.
        providers = {name: {**provider, "path": str(_profile_geo_link(home, Path(provider["path"])))}
                     for name, provider in providers.items()}
    return rules, dns, sniffer, providers


def compile_provider_geoip(rules, geo_sources=None, *, home=None):
    if _GEO_IP not in _geo_assets({"rules": rules}):
        return rules, {}
    from vpn_happ_geoip import compile_geoip

    shared_source = _GEO_IP not in (geo_sources or {})
    source = _geo_asset(_GEO_IP, geo_sources) if geo_sources else _geo_asset(_GEO_IP)
    binary = _binary()
    try:
        rewritten, providers = compile_geoip(rules, source=source, directory=ROOT / "geoip-mrs",
                                             binary=binary, include_ipv6=shared_source)
    except ValueError as error:
        if not shared_source:
            raise
        # The shared DAT may contain categories that the converter cannot represent.
        _LOG.warning("Using shared GeoIP.dat after MRS conversion failed: %s", error)
        return rules, {}
    if home is not None:
        providers = {name: {**provider, "path": str(_profile_geo_link(home, Path(provider["path"])))}
                     for name, provider in providers.items()}
    return rewritten, providers


def prepare_scenario_geoip(node, report=lambda _: None):
    """Populate the draft profile cache without starting a VPN or changing routes."""
    try:
        model = profile_model(node) or {}
        rules = profile_rules(model)
        if _GEO_IP in _geo_assets({"rules": rules}):
            report("Подготовка GeoIP")
            compile_provider_geoip(rules, model.get("geo_sources"))
    except (OSError, http.client.HTTPException, subprocess.SubprocessError) as error:
        raise ValueError("Не удалось подготовить GeoIP для сценария подписки.") from error


def _profile_geo_link(home, source, name=None):
    local = home / (name or source.name)
    target = source.resolve()
    if not local.is_symlink() or local.resolve() != target:
        local.unlink(missing_ok=True)
        local.symlink_to(target)
    return local


def _prepare(home, model, proxy, *, bittorrent=None):
    home.mkdir(mode=0o700, parents=True, exist_ok=True)
    home.chmod(0o700)
    config = _config(model, proxy, home, bittorrent=bittorrent)
    dns = config.get("dns")
    if dns is not None and not model.get("ordered_dns_policy"):
        # Preserve the order previously written by the sorted JSON serializer.
        dns = {**dns, **{key: dict(sorted(dns[key].items())) for key in (
            "nameserver-policy", "proxy-server-nameserver-policy") if key in dns}}
    geo_sources = model.get("geo_sources")
    options = {"geo_sources": geo_sources} if geo_sources else {}
    rules, dns, sniffer, providers = compile_geosite(config["rules"], dns, config.get("sniffer"), home=home, **options)
    rules, ip_providers = compile_provider_geoip(rules, geo_sources, home=home)
    config["rules"] = rules
    for key, value in (("dns", dns), ("sniffer", sniffer)):
        if value is not None:
            config[key] = value
    if providers or ip_providers:
        config["rule-providers"] = {**providers, **ip_providers}
    # GeoIP and any remaining native GeoSite matchers still use the shared DATs.
    remaining = _geo_assets(config)
    if any(zone.startswith("geosite:") for group in model.get("dns_groups", ()) if group["enabled"]
           for zone in group["zones"]):
        remaining.add(_GEO_SITE)
    if ip_providers and _GEO_IP not in remaining:
        config.pop("geodata-mode", None)
    for filename in sorted(remaining):
        source = _geo_asset(filename, geo_sources) if geo_sources else _geo_asset(filename)
        _profile_geo_link(home, source, filename)
    if not model.get("balance_strategy"):
        _write(home / "pool.json", _bytes(_pool(model, ())))
    _write(home / "config.json", (json.dumps(config, ensure_ascii=False) + "\n").encode())


def _command(home):
    return [_binary(), "-d", str(home), "-f", str(home / "config.json")]


def _check_config(home):
    try:
        result = subprocess.run([*_command(home), "-t"], stdout=subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL, timeout=30, env={**os.environ, **_CORE_MEMORY})
    except subprocess.TimeoutExpired as error:
        raise ValueError("Mihomo не завершил проверку профиля подписки.") from error
    if result.returncode:
        raise ValueError("Mihomo отклонил параметры профиля подписки.")


class _Controller(http.client.HTTPConnection):
    def __init__(self, path, timeout):
        super().__init__("localhost", timeout=timeout)
        self.path = str(path)

    def connect(self):
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.settimeout(self.timeout)
        self.sock.connect(self.path)


def _request(home, method, path, timeout=2):
    connection = _Controller(home / "controller.sock", timeout)
    try:
        connection.request(method, path)
        response = connection.getresponse()
        body = response.read(1024 * 1024 if path == "/proxies" else 64 * 1024)
        if not 200 <= response.status < 300:
            raise OSError("Profile controller returned " + str(response.status))
        return json.loads(body) if body else {}
    finally:
        connection.close()


def _delay(home, name, url, timeout):
    milliseconds = min(60_000, max(1, round(timeout * 1000)))
    route = "/proxies/" + quote(name, safe="") + "/delay?" + urlencode({
        "url": url, "timeout": milliseconds,
    })
    try:
        value = _request(home, "GET", route, milliseconds / 1000 + 1).get("delay")
        return value if type(value) is int and value > 0 else None
    except _ERRORS:
        return None


@dataclass
class _Instance:
    home: Path
    name: str
    model: dict
    port: int
    process: subprocess.Popen
    bittorrent: bool = False
    stopped: threading.Event = field(default_factory=threading.Event)
    pool_lock: threading.Lock = field(default_factory=threading.Lock)
    dns_group_ports: dict = field(default_factory=dict)
    dns_server: object = None
    dns_geosite: tuple | None = None
    selected_tags: tuple[str, ...] = ()
    initial_pool_ready: threading.Event = field(default_factory=threading.Event)


def selected_pool_tags(name):
    """Render a snapshot without waiting for profile startup, I/O or probes."""
    instance = _INSTANCES.get(name)
    if not instance or instance.stopped.is_set() or instance.process.poll() is not None:
        return ()
    return instance.selected_tags


def pool_selections():
    return {name: selected_pool_tags(name) for name, instance in tuple(_INSTANCES.items())
            if instance.model.get("policy", {}).get("balancer_tag")}


def _native_tags(model, proxies):
    policy = model["policy"]
    url = policy["probe"]["url"]
    now = proxies.get(POOL_GROUP, {}).get("now")
    single = model["balance_strategy"] in ("url-test", "fallback")
    selected = []
    for tag in policy["candidate_tags"]:
        name = model["proxies"][tag]["name"]
        info = proxies.get(name, {})
        sample = (info.get("extra") or {}).get(url, info)
        if sample.get("alive") and (not single or name == now):
            selected.append(tag)
    return tuple(selected)


def _observe_native(instance):
    # Mihomo probes and selects the servers. Only read its local status here.
    while not instance.stopped.is_set() and instance.process.poll() is None:
        try:
            proxies = _request(instance.home, "GET", "/proxies", timeout=1)["proxies"]
            instance.selected_tags = _native_tags(instance.model, proxies)
        except (*_ERRORS, KeyError, TypeError, AttributeError):
            instance.selected_tags = ()
        instance.stopped.wait(5)


def _fallback_tags(model):
    tag = model["policy"]["fallback_tag"]
    if tag in model["proxies"]:
        return (tag,)
    return tuple(key for key, proxy in model["proxies"].items()
                 if proxy["name"] == model.get("fallback_target"))


def _selection_task(label, policy, tags, capacity):
    """Expose the effective policy without putting probe tokens or proxy keys in the API."""
    from profile_pool_settings import values
    from scheduler import profile_steps

    params = values(policy)
    params["sampling"] = capacity
    params["sources"] = list(policy.get("sources", ()))
    if policy.get("custom_probe_address"):
        params["address"] = ""
    return {
        "name": label, "profile_tags": tags, "enabled": True, "interval": max(1, round(params["interval"])),
        "profile_labels": policy.get("profile_labels", {}),
        "steps": profile_steps(policy.get("balancer_tag") or "—", params, policy.get("task_flow")),
    }


def _observe(instance):
    model = instance.model
    if model.get("balance_strategy"):
        return _observe_native(instance)
    instance.selected_tags = _fallback_tags(model)
    policy = model["policy"]
    probe = policy["probe"]
    from profile_pool_settings import members

    group = policy.get("balancer_tag")
    candidates = members(model, group) if group else policy["candidate_tags"]
    observed = set(policy["observe_tags"])
    entries = [(tag, model["proxies"][tag]["name"]) for tag in candidates
               if tag in observed and tag in model["proxies"]]
    if not entries:
        return
    interval = probe["interval_seconds"]
    capacity = min(probe["sampling"], 128)
    history = {tag: deque(maxlen=capacity) for tag, _ in entries}
    from proxy_manager import health_labels
    from scheduler import SCHEDULER

    # The task is owned by this profile generation. Never save its probes,
    # credentials or short-lived history in the user's scheduler-tasks.json.
    next_check = dict.fromkeys(history, time.monotonic())
    latest = {}
    # A previous generation may be relaunched from its old directory during rollback.
    # Confirm the first selection even when it happens to be the fallback.
    needs_sync = True
    task = _selection_task(health_labels([instance.name]).get(instance.name) or instance.name,
                           policy, list(history), capacity)

    def alive():
        return not instance.stopped.is_set() and instance.process.poll() is None

    def measure(entry):
        tag, name = entry
        delay = _delay(instance.home, name, probe["url"], probe["timeout_seconds"])
        return tag, time.monotonic(), delay

    def collect(force):
        now = time.monotonic()
        due = [entry for entry in entries if force or next_check[entry[0]] <= now]
        measurements = list(pool.map(measure, due))
        network_down = (probe.get("connectivity") and any(delay is None for _, _, delay in measurements)
                        and _delay(instance.home, "DIRECT", probe["connectivity"], probe["timeout_seconds"]) is None)
        for tag, measured, delay in measurements:
            if delay is not None or not network_down:
                history[tag].append((measured, delay))
            latest[tag] = {"success": delay is not None, "time_ms": delay if delay is not None else -1}
            spread = random.uniform(0.75, 1.25) if probe["mode"] == "burst" else 1
            next_check[tag] = measured + interval * spread
        times = [result["time_ms"] for result in latest.values() if result["success"]]
        return {"success": bool(times), "time_ms": min(times, default=-1), "successful_count": len(times),
                "failed_count": len(latest) - len(times), "results": dict(latest)}

    def execute(template, inputs):
        nonlocal needs_sync
        if template == "profile_probe":
            return collect(inputs.get("force", False))
        if template != "profile_rank":
            raise ValueError("Unknown profile task step")
        selected = rank_outbounds(policy, {tag: tuple(samples) for tag, samples in history.items()})
        desired = selected or _fallback_tags(model)
        changed = desired != instance.selected_tags
        if changed or needs_sync:
            with instance.pool_lock:
                if not alive():
                    return {"success": False, "changed": False, "selected_count": 0, "selected": []}
                try:
                    _write(instance.home / "pool.json", _bytes(_pool(model, selected)))
                    _request(instance.home, "PUT", "/providers/proxies/" + POOL_PROVIDER)
                except _ERRORS:
                    # Do not publish a selection that the local core has not accepted.
                    needs_sync = True
                    raise RuntimeError("Не удалось обновить пул маршрутов профиля Mihomo") from None
                needs_sync = False
                instance.selected_tags = desired
                instance.initial_pool_ready.set()
        return {"success": True, "changed": changed, "selected_count": len(desired), "selected": list(desired)}

    with ThreadPoolExecutor(max_workers=min(probe.get("parallel", 4), len(entries))) as pool:
        SCHEDULER.run_profile("pool-" + instance.name, task, execute,
                              lambda: max(0, min(next_check.values()) - time.monotonic()), alive)


def _stop(instance):
    instance.stopped.set()
    instance.initial_pool_ready.set()
    if instance.dns_server:
        _DNS_INSTANCES.pop(_group_dns_port(instance.port), None)
        instance.dns_server.shutdown()
        instance.dns_server.server_close()
    with instance.pool_lock:
        process = instance.process
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=2)


def _stop_orphan(home):
    """Only stop a recorded child with this exact private config and binary."""
    try:
        pid = int((home / "pid").read_text())
        executable = os.readlink(f"/proc/{pid}/exe").removesuffix(" (deleted)")
        arguments = Path(f"/proc/{pid}/cmdline").read_bytes().rstrip(b"\0").split(b"\0")[1:]
        expected = [b"-d", os.fsencode(home), b"-f", os.fsencode(home / "config.json")]
        if Path(executable) != Path(_binary()).resolve() or arguments != expected:
            return
        os.kill(pid, signal.SIGTERM)
        deadline = time.monotonic() + 2
        while Path(f"/proc/{pid}/exe").is_symlink() and time.monotonic() < deadline:
            time.sleep(0.05)
    except (OSError, ValueError):
        return


def _reap_orphans():
    with _LOCK:
        if not ROOT.is_dir():
            return
        running = {instance.home for instance in _INSTANCES.values()}
        for parent in ROOT.iterdir():
            if not parent.is_dir() or not re.fullmatch(r"[a-f0-9]{16}", parent.name):
                continue
            for home in parent.iterdir():
                if home not in running and home.is_dir() and re.fullmatch(r"[a-f0-9]{16}", home.name):
                    _stop_orphan(home)


def _socks_ready(port):
    with socket.create_connection(("127.0.0.1", port), timeout=0.25) as socks:
        socks.sendall(b"\x05\x01\x00")
        with socks.makefile("rb") as stream:
            return stream.read(2) == b"\x05\x00"


def _rule_providers_ready(home, expected):
    if not expected:
        return True
    providers = _request(home, "GET", "/providers/rules", timeout=0.25).get("providers") or {}
    return all((providers.get(name) or {}).get("ruleCount", 0) > 0 for name in expected)


def _launch(home, name, model, port, *, bittorrent=False):
    (home / "controller.sock").unlink(missing_ok=True)
    config = json.loads((home / "config.json").read_bytes())
    # An empty attribute selection is valid and does not have any rules to load.
    expected = [name for name, spec in config.get("rule-providers", {}).items() if Path(spec["path"]).stat().st_size]
    process = subprocess.Popen(_command(home), stdout=subprocess.DEVNULL,
                               stderr=subprocess.DEVNULL,
                               env={**os.environ, **_CORE_MEMORY})
    instance = _Instance(home, name, model, port, process, bittorrent=bittorrent)
    instance.dns_group_ports = {row["proxy"]: row["port"] for row in config.get("listeners", ())
                                if row["name"].startswith(DNS_GROUP_LISTENER_PREFIX)}
    try:
        _write(home / "pid", str(process.pid).encode())
        deadline = time.monotonic() + 5
        while process.poll() is None and time.monotonic() < deadline:
            try:
                _request(home, "GET", "/version", timeout=0.25)
                if (_rule_providers_ready(home, expected)
                        and all(_socks_ready(candidate) for candidate in
                                (port, *_priority_ports(port).values(), *instance.dns_group_ports.values()))):
                    break
                time.sleep(0.05)
            except _ERRORS:
                time.sleep(0.05)
        else:
            raise ValueError("Локальный профиль Mihomo не запустился.")
        if "dns_groups" in model and (model.get("dns") or {}).get("enable"):
            from dns_forwarder import start_profile_dns
            from profile_geosite import _stamp

            path = home / _GEO_SITE
            if path.is_file():
                instance.dns_geosite = path, _stamp(path.stat())
                for group in model["dns_groups"]:
                    if group["enabled"]:
                        for zone in group["zones"]:
                            if zone.startswith("geosite:"):
                                from profile_geosite import _selector

                                category, _ = _selector(zone.removeprefix("geosite:"))
                                _dns_geosite_span(*instance.dns_geosite, category)
            dns_port = _group_dns_port(port)
            instance.dns_server = start_profile_dns(dns_port)
            _DNS_INSTANCES[dns_port] = instance
    except BaseException:
        _stop(instance)
        raise
    threading.Thread(target=_observe, args=(instance,), daemon=True,
                     name="profile-pool-task").start()
    return instance


def ensure(node, *, include_scenario=True):
    """Make one saved profile reachable on its loopback SOCKS port."""
    model = profile_model(node) if include_scenario else connection_model(node)
    if not model:
        return False
    proxy = node["proxy"]
    name = proxy["name"]
    bittorrent = _use_bittorrent(model)
    effective = dict(model)
    if not bittorrent:
        effective.pop("bittorrent_positions", None)
    snapshot = {"profile": effective, "proxy": proxy, "priority_ports": _priority_ports(proxy["port"])}
    sources = model.get("geo_sources")
    assets = _geo_assets(model)
    for filename, key in ((_GEO_SITE, "geosite-mrs"), (_GEO_IP, "geoip-mrs")):
        if filename in assets:
            data = (_geo_asset(filename, sources) if sources else _geo_asset(filename)).stat()
            snapshot[key] = [data.st_dev, data.st_ino, data.st_size, data.st_mtime_ns]
    generation = _digest(_bytes(snapshot))
    with _LOCK:
        ROOT.mkdir(mode=0o700, parents=True, exist_ok=True)
        profile_home = ROOT / _digest(name.encode())
        home = profile_home / generation
        previous = _INSTANCES.get(name)
        if previous is not None and previous.home == home and previous.process.poll() is None:
            previous.model = model
            return True
        profile_home.mkdir(mode=0o700, exist_ok=True)
        profile_home.chmod(0o700)
        if previous is None:
            for old_home in profile_home.iterdir():
                if old_home.is_dir() and re.fullmatch(r"[a-f0-9]{16}", old_home.name):
                    _stop_orphan(old_home)
        try:
            _prepare(home, model, proxy, bittorrent=bittorrent)
            _check_config(home)
        except _ERRORS:
            shutil.rmtree(home, ignore_errors=True)
            raise
        if previous is not None:
            _stop(previous)
            _INSTANCES.pop(name, None)
        try:
            _INSTANCES[name] = _launch(home, name, model, proxy["port"], bittorrent=bittorrent)
        except _ERRORS:
            shutil.rmtree(home, ignore_errors=True)
            if previous is not None and previous.home != home:
                try:
                    compatible = _use_bittorrent(previous.model)
                    if compatible != previous.bittorrent:
                        _prepare(previous.home, previous.model, {"port": previous.port}, bittorrent=compatible)
                        _check_config(previous.home)
                    _INSTANCES[name] = _launch(previous.home, previous.name, previous.model, previous.port,
                                                bittorrent=compatible)
                except _ERRORS:
                    _LOG.warning("Предыдущий локальный профиль Mihomo не восстановился")
            raise
        if previous is not None and previous.home != home:
            shutil.rmtree(previous.home, ignore_errors=True)
        return True


def ensure_primary(settings):
    from provider_priority import active_profile, profile_for_route

    scenario = active_profile(settings)
    if node := scenario or profile_for_route(settings["main_proxy"]):
        ensure(node, include_scenario=scenario is not None)


def _validate_profile_model(model, proxy):
    ROOT.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="validate-", dir=ROOT) as temp:
        home = Path(temp)
        _prepare(home, model, proxy)
        _check_config(home)


def validate_scenario_models(nodes):
    for node in nodes:
        _validate_profile_model(profile_model(node), node["proxy"])


def validate_connection_models(nodes):
    for node in nodes:
        _validate_profile_model(connection_model(node), node["proxy"])


def apply_profile_updates(db, nodes, *, validate_scenario=False):
    """Validate edited profiles before saving, starting only routes in use."""
    from profile_requirements import required_profiles
    from provider_priority import active_profile

    required = required_profiles(db)
    selected = active_profile(db=db)
    for node in nodes:
        proxy = node["proxy"]
        include_scenario = node is selected
        if not include_scenario and (validate_scenario or proxy["name"] not in required):
            model = profile_model(node) if validate_scenario else connection_model(node)
            _validate_profile_model(model, proxy)
        if proxy["name"] in required:
            ensure(node, include_scenario=include_scenario)


def _retire(name):
    if instance := _INSTANCES.get(name):
        _stop(instance)
        _INSTANCES.pop(name)
        shutil.rmtree(instance.home, ignore_errors=True)


@contextmanager
def _manual_slot(temporary):
    # Bulk checks submit one request per row. Share a running check of the
    # same profile, without keeping several idle cores alive at once.
    with _MANUAL_SLOT:
        _MANUAL_SLOT.wait_for(lambda: not temporary or not _MANUAL_TEMPORARY
                              or temporary <= _MANUAL_TEMPORARY.keys())
        _MANUAL_TEMPORARY.update(temporary)
    try:
        yield
    finally:
        with _MANUAL_SLOT:
            for name in temporary:
                _MANUAL_TEMPORARY[name] -= 1
                if _MANUAL_TEMPORARY[name] == 0:
                    del _MANUAL_TEMPORARY[name]
            _MANUAL_SLOT.notify_all()


@contextmanager
def manual_check(names):
    """Keep profiles alive and report whether this check needs a temporary core."""
    from profile_requirements import required_profiles
    from proxy_manager import read
    from vpn_clients import LOCK as clients_lock

    names = set(names)
    with clients_lock:
        db = read()
        profiles = names.intersection(node["proxy"]["name"] for node in db["nodes"] if node.get("provider_profile"))
        temporary = profiles - required_profiles(db) if profiles else set()
    if not profiles:
        yield False
        return

    with _manual_slot(temporary), _pin_profiles(profiles):
        # A cold leastLoad profile starts with just its fallback. Give the
        # scheduler one bounded window to install the selected pool before
        # measuring it. Never hold the client or runtime locks while waiting.
        deadline = time.monotonic() + 2
        for name in temporary:
            instance = _INSTANCES.get(name)
            if instance and not instance.model.get("balance_strategy") and instance.model["policy"].get("balancer_tag"):
                instance.initial_pool_ready.wait(max(0, deadline - time.monotonic()))
        yield bool(temporary)


@contextmanager
def _pin_profiles(names):
    from profile_requirements import required_profiles
    from provider_priority import active_profile
    from proxy_manager import read
    from vpn_clients import LOCK as clients_lock

    pinned = []
    try:
        with clients_lock, _LOCK:
            db = read()
            selected = active_profile(db=db)
            for node in db["nodes"]:
                name = node["proxy"]["name"]
                if name in names and node.get("provider_profile"):
                    _MANUAL_CHECKS[name] += 1
                    pinned.append(name)
                    ensure(node, include_scenario=node is selected)
        yield
    finally:
        if pinned:
            with clients_lock, _LOCK:
                idle = []
                for name in pinned:
                    _MANUAL_CHECKS[name] -= 1
                    if _MANUAL_CHECKS[name] == 0:
                        del _MANUAL_CHECKS[name]
                        idle.append(name)
                if idle:
                    try:
                        required = required_profiles(read())
                        for name in idle:
                            if name not in required:
                                _retire(name)
                    except _ERRORS:
                        _LOG.warning("Не удалось остановить профиль после ручной проверки Mihomo")


def reconcile(db):
    """Keep routes in use and profiles under manual check running."""
    from profile_requirements import required_profiles
    from provider_priority import active_profile

    routes = {node["proxy"]["name"]: node for node in db["nodes"] if node.get("provider_profile")}
    required = required_profiles(db) if routes else set()
    selected = active_profile(db=db) if routes else None
    failed = []
    with _LOCK:
        for name in set(_INSTANCES).difference(required, _MANUAL_CHECKS):
            _retire(name)
        for name, node in routes.items():
            if name in required:
                try:
                    ensure(node, include_scenario=node is selected)
                except _ERRORS:
                    failed.append(name)
    return failed


def start():
    """Supervise saved profile routes independently of the primary tunnel."""
    global _SUPERVISOR
    with _LOCK:
        if _SUPERVISOR is not None and _SUPERVISOR.is_alive():
            return

        def watch():
            import proxy_manager
            from vpn_clients import LOCK as clients_lock
            try:
                _reap_orphans()
            except _ERRORS:
                _LOG.warning("Не удалось завершить предыдущие процессы профилей Mihomo")
            previous = []
            while True:
                try:
                    with clients_lock:
                        failed = reconcile(proxy_manager.read())
                    if failed != previous:
                        if failed:
                            _LOG.warning("Не запустилось локальных профилей Mihomo: %s", len(failed))
                        previous = failed
                except _ERRORS:
                    _LOG.warning("Не удалось прочитать состояние профилей Mihomo")
                time.sleep(30 if previous else 5)

        _SUPERVISOR = threading.Thread(target=watch, daemon=True, name="vpn-profile-runtime")
        _SUPERVISOR.start()


@atexit.register
def _shutdown():
    for instance in tuple(_INSTANCES.values()):
        try:
            _stop(instance)
        except _ERRORS:
            _LOG.warning("Не удалось остановить локальный профиль Mihomo")
