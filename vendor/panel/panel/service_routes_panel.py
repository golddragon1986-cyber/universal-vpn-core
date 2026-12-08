from ui_i18n import text as _ui, message as _ui_message
from durable_io import replace as durable_replace
#!/usr/bin/env python3
import copy
import uuid
import html
import ipaddress
import json
import os
import re
import subprocess
import tempfile
import threading
import time
import urllib.request
from contextlib import contextmanager
from pathlib import Path
from urllib.parse import parse_qs, quote, urlencode

BASE = "/etc/mihomo/rules"
DATA = os.path.join(BASE, "service-routes.json")
BUILDER = os.path.join(BASE, "build-service-routes.py")
# Match the boot-time budget for compiling the same rule sets.
BUILDER_TIMEOUT = 240
DOMAIN_BUILDER = os.path.join(BASE, "update-ru-blocked.sh")
SERVICE_LOOKUP_LOCK = threading.Lock()
MRS_DOMAIN_CACHE_LOCK = threading.Lock()
DOMAIN_RE = re.compile(
    r"(?=.{1,253}$)(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)"
    r"(?:\.(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?))*"
)

def esc(value):
    return html.escape(str(value), quote=True)

def service_edit_url(item):
    service_id = item.get("id") or "name:" + item["name"]
    return "/?tab=services&service_id=" + quote(service_id, safe="") + "#service-editor"

def read_services(*, normalize=True):
    from configuration_draft import state_path
    with open(state_path(DATA), encoding="utf-8") as f:
        items = json.load(f)
    if not isinstance(items, list):
        raise ValueError("Ожидался список правил")
    if not normalize:
        return items
    for item in items:
        if not item.get("target"): item["target"] = "SELECTOR"
        if (item.get("quick_scenario") == "outside-ru" and item["name"] == "ru-available-only-inside"
                and not (item.get("scenario_deferred") or item.get("scenario_geo_configured"))
                and item["target"] == "DIRECT" and item.get("dns_answer") in {None, "fake-ip"}):
            item["target"] = "TRANSIT"
            item.pop("dns_answer", None)
    return items


def service_rule_count(item):
    if tree := item.get("conditions"):
        from service_rule_conditions import leaves
        return sum(1 for _ in leaves(tree))
    return item.get("geo_count", 0) + sum(
        1 if isinstance(value, str) else len(value)
        for key in ("domains", "exact_domains", "keyword_domains", "regex_domains", "networks", "port_matches")
        if (value := item.get(key))
    )


@contextmanager
def mrs_domains(path):
    from geodata_service_files import mrs_command

    cache = path.with_suffix(".domains")
    with MRS_DOMAIN_CACHE_LOCK:
        source_stat = path.stat()
        if not cache.exists() or cache.stat().st_ctime_ns < source_stat.st_ctime_ns:
            with tempfile.TemporaryDirectory(prefix=".domain-cache-", dir=path.parent) as temp:
                output = os.path.join(temp, "domains.txt")
                subprocess.run(
                    mrs_command(131072, "domain", "mrs", str(path), output),
                    env={**os.environ, "GOGC": "35", "GOMEMLIMIT": "80MiB"},
                    capture_output=True, check=True, timeout=30,
                )
                current = path.stat()
                if (current.st_ino, current.st_ctime_ns) != (source_stat.st_ino, source_stat.st_ctime_ns):
                    raise OSError("Набор доменов изменился во время чтения.")
                os.replace(output, cache)
        rules = cache.open(encoding="utf-8")
    with rules:
        yield rules


def service_domains_for_listing(item):
    if item.get("conditions"):
        return
    from geodata_service_files import provider_file
    for key in ("domains", "exact_domains"):
        values = item.get(key, [])
        yield from ([values] if isinstance(values, str) else values)
    for provider in item.get("geo_sets", []):
        path, behavior, _ = provider_file(provider)
        if behavior == "domain":
            with mrs_domains(path) as rules:
                for line in rules:
                    yield line.strip().removeprefix("+.").removeprefix(".")


def matching_services(items, query):
    query = query.strip()
    try:
        address = ipaddress.ip_address(query)
    except ValueError:
        pass
    else:
        from routes_table_ui import service_networks

        return [
            item for item in items
            if not item.get("conditions")
            and any(address in ipaddress.ip_network(network, strict=False) for network in service_networks(item))
        ]

    from geodata_service_files import provider_file

    name = query.rstrip(".").encode("idna").decode().lower()
    if not DOMAIN_RE.fullmatch(name):
        raise ValueError("Введите IP-адрес или домен без схемы и пути.")
    labels = name.split(".")
    suffixes = {".".join(labels[index:]) for index in range(len(labels))}

    def matches(kind, value):
        if name in value.lower():
            return True
        if kind == "DOMAIN-REGEX":
            try:
                return bool(re.search(value, name))
            except re.error:
                return False
        value = value.lower().rstrip(".")
        if kind == "DOMAIN-SUFFIX":
            return value in suffixes
        if kind == "DOMAIN-KEYWORD":
            return value in name
        return kind == "DOMAIN" and value == name

    def provider_matches(provider):
        path, behavior, fmt = provider_file(provider)
        if behavior == "ipcidr":
            return False
        if fmt == "text":
            with path.open(encoding="utf-8") as rules:
                return any(matches(*line.strip().split(",", 1)) for line in rules if "," in line)
        with mrs_domains(path) as rules:
            for line in rules:
                value = line.strip()
                if value.startswith("."):
                    if name in value.lower() or (value[1:] != name and value[1:] in suffixes):
                        return True
                    continue
                kind = "DOMAIN-SUFFIX" if value.startswith("+.") else "DOMAIN"
                if matches(kind, value.removeprefix("+.")):
                    return True
        return False

    fields = {"domains": "DOMAIN-SUFFIX", "exact_domains": "DOMAIN",
              "keyword_domains": "DOMAIN-KEYWORD", "regex_domains": "DOMAIN-REGEX"}
    result = []
    for item in items:
        if item.get("conditions"):
            continue
        for key, kind in fields.items():
            values = item.get(key, [])
            if any(matches(kind, value) for value in ([values] if isinstance(values, str) else values)):
                result.append(item)
                break
        else:
            if any(provider_matches(provider) for provider in item.get("geo_sets", [])):
                result.append(item)
    return result


def effective_domain_rules(items, domains):
    """Find the first enabled terminating domain rule for each displayed name."""
    from geodata_service_files import provider_file

    remaining = set(domains)
    owners = {}
    suffixes = {name: {name[index + 1:] for index, char in enumerate(name) if char == "."} | {name}
                for name in remaining}
    suffix_names = {}
    for name, values in suffixes.items():
        for value in values:
            suffix_names.setdefault(value, set()).add(name)

    def match(kind, value, name):
        if kind == "DOMAIN-REGEX":
            try:
                return re.search(value, name) is not None
            except re.error:
                return False
        value = value.lower().rstrip(".")
        if kind == "DOMAIN-SUFFIX":
            return value in suffixes[name]
        if kind == "DOMAIN-SUFFIX-ONLY":
            return name != value and value in suffixes[name]
        if kind == "DOMAIN-KEYWORD":
            return value in name
        return kind == "DOMAIN" and value == name

    for item in items:
        if not remaining:
            break
        if (not item.get("enabled", True) or item.get("port_matches") or item.get("conditions")
                or item.get("target", "").upper() == "PASS"):
            continue
        def collect(kind, value):
            if kind in {"DOMAIN-SUFFIX", "DOMAIN-SUFFIX-ONLY"}:
                candidates = suffix_names.get(value.lower().rstrip("."), set()) & remaining
            elif kind == "DOMAIN":
                candidates = {value.lower().rstrip(".")} & remaining
            else:
                candidates = tuple(remaining)
            for name in candidates:
                if match(kind, value, name):
                    owners[name] = item
                    remaining.remove(name)
        for key, kind in (("domains", "DOMAIN-SUFFIX"), ("exact_domains", "DOMAIN"),
                          ("keyword_domains", "DOMAIN-KEYWORD"), ("regex_domains", "DOMAIN-REGEX")):
            values = item.get(key, [])
            for value in ([values] if isinstance(values, str) else values):
                collect(kind, value)
        for provider in item.get("geo_sets", []):
            if not remaining:
                break
            path, behavior, fmt = provider_file(provider)
            if behavior == "ipcidr":
                continue
            if fmt == "text":
                with path.open(encoding="utf-8") as rules:
                    for line in rules:
                        if "," in line:
                            collect(*line.strip().split(",", 1))
                        if not remaining:
                            break
            else:
                with mrs_domains(path) as rules:
                    for line in rules:
                        value = line.strip()
                        if value.startswith("+."):
                            collect("DOMAIN-SUFFIX", value[2:])
                        elif value.startswith("."):
                            collect("DOMAIN-SUFFIX-ONLY", value[1:])
                        else:
                            collect("DOMAIN", value)
                        if not remaining:
                            break
    return owners

SOURCE_REPO = "v2fly/domain-list-community"
CATALOG_CACHE = os.path.join(BASE, "domain-list-community-catalog.json")
CATALOG_TREE_URL = "https://api.github.com/repos/v2fly/domain-list-community/git/trees/master?recursive=1"
CATALOG_RAW_URL = "https://raw.githubusercontent.com/v2fly/domain-list-community/master/data/"


def fetch_source_catalog(refresh=False):
    if not refresh:
        try:
            with open(CATALOG_CACHE, encoding="utf-8") as f:
                cached = json.load(f)
            if time.time() - float(cached.get("fetched_at", 0)) < 86400 and isinstance(cached.get("services"), list):
                return cached
        except (OSError, ValueError, TypeError):
            pass
    request = urllib.request.Request(
        CATALOG_TREE_URL,
        headers={"User-Agent": "Mihomo-Control/1.0", "Accept": "application/vnd.github+json"},
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        payload = json.loads(response.read(8 * 1024 * 1024 + 1).decode("utf-8"))
    if payload.get("truncated"):
        raise RuntimeError("GitHub вернул неполный каталог правил")
    services = []
    for entry in payload.get("tree", []):
        path = entry.get("path", "")
        name = path[5:] if path.startswith("data/") else ""
        if entry.get("type") == "blob" and "/" not in name and re.fullmatch(r"[A-Za-z0-9._!-]{1,120}", name):
            services.append({"name": name, "sha": entry.get("sha", "")})
    services.sort(key=lambda item: item["name"].casefold())
    result = {"fetched_at": time.time(), "tree_sha": payload.get("sha", ""), "services": services}
    fd, tmp = tempfile.mkstemp(prefix="service-catalog-", dir=BASE)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump(result, f, ensure_ascii=False)
            f.write("\n")
        durable_replace(tmp, CATALOG_CACHE)
    finally:
        if os.path.exists(tmp):
            os.unlink(tmp)
    return result


def fetch_source_domains(slug, catalog, visited=None):
    visited = visited or set()
    if slug in visited:
        return set(), set(), set(), set()
    if len(visited) >= 100:
        raise ValueError("Слишком много связанных списков в источнике")
    if slug not in catalog or not re.fullmatch(r"[A-Za-z0-9._!-]{1,120}", slug):
        raise ValueError("Источник содержит ссылку на неизвестный список: " + slug)
    visited.add(slug)
    request = urllib.request.Request(
        CATALOG_RAW_URL + quote(slug, safe=""),
        headers={"User-Agent": "Mihomo-Control/1.0"},
    )
    with urllib.request.urlopen(request, timeout=20) as response:
        raw = response.read(2 * 1024 * 1024 + 1)
    if len(raw) > 2 * 1024 * 1024:
        raise ValueError("Файл списка превышает 2 МиБ: " + slug)
    suffix_domains, exact_domains, keyword_domains, regex_domains = set(), set(), set(), set()
    for line in raw.decode("utf-8-sig", "replace").splitlines():
        line = line.partition("#")[0].strip()
        if not line:
            continue
        token = line.split()[0]
        if token.startswith("include:"):
            included = token.partition(":")[2]
            child_suffix, child_exact, child_keywords, child_regexes = fetch_source_domains(included, catalog, visited)
            suffix_domains.update(child_suffix)
            exact_domains.update(child_exact)
            keyword_domains.update(child_keywords)
            regex_domains.update(child_regexes)
            continue
        kind, sep, value = token.partition(":")
        if sep and kind in ("domain", "full"):
            exact = kind == "full"
            domain = value
            try:
                domain = domain.rstrip(".").encode("idna").decode("ascii").lower()
            except UnicodeError:
                continue
            if DOMAIN_RE.fullmatch(domain):
                (exact_domains if exact else suffix_domains).add(domain)
        elif sep and kind == "keyword":
            try:
                keyword = value.encode("idna").decode("ascii").lower()
            except UnicodeError:
                continue
            if re.fullmatch(r"[a-z0-9.-]{1,253}", keyword):
                keyword_domains.add(keyword)
        elif sep and kind == "regexp":
            if value and len(value) <= 1024 and "\n" not in value and "\r" not in value:
                regex_domains.add(value)
        elif sep:
            # Other source directives are not domain match rules.
            continue
        else:
            try:
                domain = token.rstrip(".").encode("idna").decode("ascii").lower()
            except UnicodeError:
                continue
            if DOMAIN_RE.fullmatch(domain):
                suffix_domains.add(domain)
        if len(suffix_domains) + len(exact_domains) + len(keyword_domains) + len(regex_domains) > 20000:
            raise ValueError("Список содержит больше 20 000 правил")
    return suffix_domains, exact_domains, keyword_domains, regex_domains

def source_display_name(slug):
    return " ".join(part.capitalize() for part in slug.replace("_", "-").split("-"))



def ensure_service_ids(items):
    for item in items:
        if not item.get("id"):
            item["id"]=uuid.uuid4().hex
    return items

def write_services(items, *, assign_ids=True):
    if assign_ids:
        ensure_service_ids(items)
    fd, tmp = tempfile.mkstemp(prefix="service-routes-", dir=BASE)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump(items, f, ensure_ascii=False, indent=2)
            f.write("\n")
        durable_replace(tmp, DATA)
    finally:
        if os.path.exists(tmp):
            os.unlink(tmp)

ROUTE_LABELS = {
    "SELECTOR": "Основной маршрут",
    "LOADBALANCE": "Балансировка (LOADBALANCE)",
    "TRANSIT": "Транзит через контейнер (TRANSIT)",
    "DIRECT": "Через RouterOS / реальный IP (DIRECT)",
    "REJECT": "Блокировать (REJECT)",
    "PASS": "Разрешить (PASS)",
}

def route_targets():
    host = os.environ.get("EXTERNAL_CONTROLLER_ADDRESS", "127.0.0.1")
    if host in ("0.0.0.0", "::", ""):
        host = "127.0.0.1"
    port = os.environ.get("UI_PORT", "9090")
    headers = {}
    secret = os.environ.get("UI_SECRET", "")
    if secret:
        headers["Authorization"] = "Bearer " + secret

    req = urllib.request.Request(
        f"http://{host}:{port}/proxies", headers=headers
    )
    with urllib.request.urlopen(req, timeout=4) as response:
        payload = json.load(response)

    groups = payload.get("proxies", {})
    balance = groups.get("LOADBALANCE", {})
    members = balance.get("all", [])

    if not isinstance(members, list) or not members:
        raise RuntimeError("Mihomo не вернул узлы группы LOADBALANCE")

    targets = sorted({
        str(name)[len("CHANNEL-"):] if str(name).startswith("CHANNEL-") else str(name)
        for name in members
        if isinstance(name, str) and name and name not in ROUTE_LABELS
    })
    for standard in ("LOADBALANCE", "TRANSIT", "DIRECT", "REJECT", "PASS"):
        if standard in groups:
            targets.append(standard)

    if "LOADBALANCE" not in targets:
        raise RuntimeError("В Mihomo отсутствует группа LOADBALANCE")
    from vpn_balancers import labels
    targets.extend(name for name in labels() if name in groups)
    return ["SELECTOR", *targets]


def geo_service_rules(source, category, *, file_based=False, report, scenario=None):
    if source in ("meta:geosite", "meta:geoip"):
        from geodata_catalog import download_provider
        kind = source.split(":", 1)[1]
        file_kind = "domain" if kind == "geosite" else "ip"
        provider = f"GEO-{uuid.uuid4().hex}-{file_kind}"
        if scenario:
            count = download_provider(kind, category, provider, report=report, scenario=scenario)
        else:
            count = download_provider(kind, category, provider, report=report)
        return {"geo_count": count}, [provider]
    from geodata_service_files import compile_category

    route = None
    if scenario:
        from geodata_panel import entries
        from quick_scenarios import download_route
        route = download_route(source, entries(), scenario)
    report("Чтение всего файла GeoDAT" if category == "*" else "Чтение категории GeoDAT")
    providers, count, records = compile_category(source, category, report=report,
                                                  inline_limit=0 if file_based else 20000, route=route)
    if providers:
        return {"geo_sets": providers, "geo_count": count}, providers
    rules = {}
    for key, value in records:
        if key != "ipv6":
            rules.setdefault(key, set()).add(value)
    if not rules:
        raise ValueError("В категории нет поддерживаемых доменных правил или IPv4-сетей.")
    inline = {key: sorted(values) for key, values in rules.items()}
    return {**inline, "geo_inline": inline}, []


GEO_INLINE_FIELDS = ("domains", "exact_domains", "keyword_domains", "regex_domains", "networks")


def geo_sources(item):
    if "geo_sources" in item:
        return item["geo_sources"]
    if source := item.get("geo_source"):
        return [{**source, "file_based": bool(item.get("geo_sets"))}]
    return []


def geo_inline_rules(item):
    if "geo_inline" in item:
        return item["geo_inline"]
    if item.get("geo_source") and not item.get("geo_sets"):
        return {key: item.get(key, []) for key in GEO_INLINE_FIELDS}
    return {}


def merge_geo_inline(entry, previous, incoming):
    for key in GEO_INLINE_FIELDS:
        current = set(entry.get(key, []))
        old = set(previous.get(key, []))
        new = set(incoming.get(key, []))
        entry[key] = sorted((new - (old - current)) | (current - old))
    entry["geo_inline"] = {key: sorted(values) for key, values in incoming.items()}


def append_geo_sources(entry, sources, report, created, *, replace=False, node_dns=None):
    """Compile new references and preserve manual entries when rebuilding a rule."""
    import geodata_panel
    from quick_scenarios import download_route, scenario_owner

    owner = scenario_owner(entry)
    scope = {"scenario": owner} if owner else {}
    previous = geo_inline_rules(entry)
    incoming = {key: set() if replace else set(previous.get(key, [])) for key in GEO_INLINE_FIELDS}
    references = [] if replace else list(geo_sources(entry))
    providers = [] if replace else list(entry.get("geo_sets", []))
    count = 0 if replace else entry.get("geo_count", 0)
    for reference in sources:
        sid, category = reference["id"], reference["category"]
        row = None
        if sid.startswith("meta:"):
            if sid not in {"meta:geosite", "meta:geoip"} or category == "*":
                raise ValueError("Некорректная категория GeoDAT.")
        else:
            row = geodata_panel.entries().get(sid)
            if not row or not (row.get("file") or row.get("url")):
                raise ValueError("Источник GeoDAT больше не найден.")
            if category != "*" and row.get("kind") != "geodat":
                raise ValueError("Выберите категорию из источника GeoDAT.")
        name = (row.get("name") or sid) if row else category

        def step(message):
            report(f"{name} · {message}")

        if row and (category == "*" or entry.get("scenario_deferred")) and row.get("url") and not (
                row.get("file") and (geodata_panel.ROOT / row["file"]).is_file()):
            step("Скачивание источника GeoDAT")
            route = download_route(sid, geodata_panel.entries(), owner) if entry.get("scenario_deferred") else None
            geodata_panel.handle({"operation": "refresh", "id": sid, "token": geodata_panel.TOKEN},
                                 progress=step, vpn_route=route if route != "DIRECT" else None,
                                 node_dns=node_dns, **scope)
        rules, compiled = geo_service_rules(
            sid, category, file_based=reference.get("file_based", False), report=step, **scope
        )
        created.extend(compiled)
        providers.extend(compiled)
        count += rules.get("geo_count", 0)
        references.append({**reference, "file_based": bool(compiled)})
        for key in GEO_INLINE_FIELDS:
            incoming[key].update(rules.get(key, []))
    merge_geo_inline(entry, previous, incoming)
    entry.pop("geo_source", None)
    entry.pop("geo_sets", None)
    entry.pop("geo_count", None)
    entry["geo_sources"] = references
    if providers:
        entry.update(geo_sets=providers, geo_count=count)


def change_geo_selection(entry, data, report, created):
    def key(ref):
        return ref["id"], ref["category"].casefold()

    sources = geo_sources(entry)
    choices = {}
    if data.get("geo_files_present") == ["1"]:
        choices[True] = [(sid, "*") for sid in data.get("geo_file", [])]
    if data.get("geo_categories_present") == ["1"]:
        chosen = []
        for raw in data.get("geo_category_ref", []):
            try:
                pair = json.loads(raw)
            except ValueError:
                pair = None
            if (not isinstance(pair, list) or len(pair) != 2 or not all(isinstance(s, str) and s for s in pair)
                    or pair[1] == "*" or len(pair[1]) > 256):
                raise ValueError("Некорректная категория GeoDAT.")
            chosen.append(tuple(pair))
        choices[False] = chosen
    requested = {
        (sid, category.casefold()): {"id": sid, "category": category, "whole_file": whole,
                                     "file_based": True, "user_selected": True}
        for whole, rows in choices.items() for sid, category in rows
    }
    existing = {key(ref) for ref in sources}
    retained = [ref for ref in sources if (ref["category"] == "*") not in choices or key(ref) in requested]
    added = [ref for identity, ref in requested.items() if identity not in existing]
    replaced = len(retained) != len(sources)
    if not replaced and not added:
        return []
    from quick_scenarios import scenario_owner
    if owner := scenario_owner(entry):
        from geodata_panel import entries, register_source
        from quick_scenarios import scenario_kind, scenario_sources, sources_for
        from routing_panel import read_settings

        settings = read_settings()
        available = scenario_sources(scenario_kind(settings, owner), entries())
        members = sources_for(owner, available, read_services(), settings)
        for ref in added:
            sid = ref["id"]
            if sid in {"meta:geosite", "meta:geoip"} and "catalog-index" in members:
                continue
            if sid not in members:
                raise ValueError("Добавьте источник GeoDAT в сценарий.")
            if sid.startswith("preset-source:") and not entry.get("scenario_deferred"):
                source = available[sid]
                ref["id"] = register_source(source["name"], source["url"], source["route"], reuse=True, scenario_created=True)
    if entry.get("scenario_deferred"):
        entry["geo_sources"] = retained + added
        return []
    obsolete = list(entry.get("geo_sets", [])) if replaced else []
    append_geo_sources(entry, retained + added if replaced else added, report, created, replace=replaced)
    if entry.get("scenario_rule"):
        entry["scenario_geo_configured"] = True
    return obsolete


def handle_action(data, report=lambda _stage: None, after_commit=None):
    from quick_scenarios import pending_exception_rules, scenario_id, scenario_owner, service_rows

    action = data.get("action", [""])[0]
    owner = data.get("owner_scenario", [""])[0] or None
    if owner:
        scenario_id(owner)
    items = read_services()
    original = copy.deepcopy(items)
    service_id=data.get("service_id",[""])[0]
    if owner and (service_id.startswith("preset:") or action == "service_move"):
        from geodata_panel import entries
        from routing_panel import read_settings
        items.extend(pending_exception_rules(owner, items, entries(), read_settings()))
    if service_id:
        matches=[i for i,item in enumerate(items) if (owner is None or scenario_owner(item) == owner)
                 and (item.get("id")==service_id or ("name:"+str(item.get("name","")))==service_id)]
        if len(matches)!=1:
            raise ValueError("Правило уже удалено или изменено. Обновите список.")
        data=dict(data)
        data["index"]=[str(matches[0])]
    index = int(data.get("index", ["-1"])[0])
    if 0 <= index < len(items):
        current_owner = scenario_owner(items[index])
        if owner and current_owner != owner:
            raise ValueError("Правило не принадлежит выбранному сценарию.")
        if current_owner and not items[index].get("quick_scenario"):
            items[index]["quick_scenario"] = current_owner
            items[index]["scenario_rule"] = items[index]["name"].casefold()

    extra_message = ""
    created_providers = []
    removed_providers = []
    checked_entry = None
    if action == "service_save":
        from service_port_rules import parse_port_matches
        from service_rule_conditions import validate_native

        name = data.get("name", [""])[0].strip()
        target = data.get("target", ["SELECTOR"])[0].strip() or "SELECTOR"
        if index >= len(items):
            raise ValueError("Неверный индекс правила")
        previous = items[index] if index >= 0 else {}
        conditions = previous.get("conditions")
        if "conditions" in data:
            try:
                conditions = json.loads(data["conditions"][0] or "null")
            except (TypeError, ValueError, RecursionError):
                raise ValueError("Проверьте расширенные условия правила.") from None
        if conditions is not None:
            validate_native(conditions)
        raw_domains = data.get("domains", [""])[0] if conditions is None else ""
        editing_ports = any(key in data for key in ("port_matches_present", "port_protocol", "destination_ports"))
        port_matches = (parse_port_matches(data.get("port_protocol", ()), data.get("destination_ports", ()))
                        if conditions is None else previous.get("port_matches", ()))
        from router_routes import validate_destination
        domains, exact_domains, keyword_domains, regex_domains, networks = [], [], [], [], []
        for raw_line in raw_domains.splitlines():
            raw_line = raw_line.strip()
            if not raw_line:
                continue
            tokens = [raw_line] if raw_line.lower().startswith("regexp:") else re.split(r"[,;\s]+", raw_line)
            for raw_domain in tokens:
                raw_domain = raw_domain.strip()
                if not raw_domain:
                    continue
                bare_ip = re.fullmatch(r"[0-9]+(?:\.[0-9]+){3}", raw_domain)
                if bare_ip or ("/" in raw_domain and ":" not in raw_domain):
                    network = validate_destination(raw_domain + "/32" if bare_ip else raw_domain)
                    if network not in networks:
                        networks.append(network)
                    continue
                kind, sep, value = raw_domain.partition(":")
                if sep and kind.lower() == "regexp":
                    if not value or len(value) > 1024 or "\n" in value or "\r" in value:
                        raise ValueError("Недопустимое регулярное выражение")
                    if value not in regex_domains:
                        regex_domains.append(value)
                    continue
                if sep and kind.lower() == "keyword":
                    keyword = value.lower().rstrip(".")
                    if not re.fullmatch(r"[a-z0-9.-]{1,253}", keyword):
                        raise ValueError("Недопустимое ключевое слово: " + value)
                    if keyword not in keyword_domains:
                        keyword_domains.append(keyword)
                    continue
                exact = bool(sep and kind.lower() == "full")
                if sep and kind.lower() not in ("full", "domain"):
                    raise ValueError("Неизвестный тип доменного правила: " + kind)
                domain = (value if sep else raw_domain).lower().rstrip(".")
                if not DOMAIN_RE.fullmatch(domain):
                    raise ValueError("Недопустимый домен: " + raw_domain)
                target_list = exact_domains if exact else domains
                if domain not in target_list:
                    target_list.append(domain)

        if not name or len(name) > 100:
            raise ValueError("Название правила обязательно, максимум 100 символов")
        previous_answer = previous.get("dns_answer", "auto")
        answer = data.get("dns_answer", [previous_answer])[0] if conditions is None else previous_answer
        if answer not in {"auto", "fake-ip", "real-ip"}:
            raise ValueError("Недопустимый DNS-ответ")
        if target not in route_targets():
            raise ValueError("Недопустимая группа маршрутизации")

        entry = {
            "name": name,
            "target": target,
            "dns_answer": answer,
            "domains": domains,
            "exact_domains": exact_domains,
            "keyword_domains": keyword_domains,
            "regex_domains": regex_domains,
            "networks": networks,
            "enabled": True
        }
        if index >= 0:
            entry["enabled"] = bool(previous.get("enabled", True))
            for key in ("id", "source_repo", "source_service", "source_sha", "geo_source", "geo_sources", "geo_sets",
                        "geo_count", "geo_inline", "quick_scenario", "scenario_rule", "scenario_custom",
                        "scenario_deferred", "scenario_geo_configured", "routeros_export"):
                if key in previous:
                    entry[key] = previous[key]
            items[index] = entry
        else:
            entry["routeros_export"] = False
            if owner:
                entry.update(quick_scenario=owner, scenario_custom=True)
            items.append(entry)
        if conditions is not None:
            entry["conditions"] = conditions
            for key in ("domains", "exact_domains", "keyword_domains", "regex_domains", "networks"):
                entry[key] = previous.get(key, [])
        elif not editing_ports:
            port_matches = previous.get("port_matches", ())
        if port_matches:
            entry["port_matches"] = port_matches
        if conditions is None and any(data.get(field) == ["1"] for field in ("geo_files_present", "geo_categories_present")):
            from geodata_service_files import remove_providers
            try:
                removed_providers = change_geo_selection(entry, data, report, created_providers)
            except Exception:
                remove_providers(created_providers)
                raise
        checked_entry = entry

    elif action == "service_geodata_import":
        source = data.get("geo_id", [""])[0]
        category = data.get("geo_category", [""])[0]
        name = data.get("name", [""])[0].strip()
        target = data.get("target", ["SELECTOR"])[0] or "SELECTOR"
        if target not in route_targets():
            raise ValueError("Недопустимая группа маршрутизации")
        if not 1 <= len(name) <= 100:
            raise ValueError("Укажите название правила до 100 символов")
        entry = next((item for item in items if not scenario_owner(item)
                      and item["name"].casefold() == name.casefold()), None)
        existing = entry is not None
        if not existing:
            entry = {"name": name, "target": target, "enabled": True, "routeros_export": False}
        if entry.get("conditions"):
            raise ValueError("Добавьте GeoDAT в обычном режиме правила.")
        sources = geo_sources(entry)
        if any(ref["id"] == source and ref["category"].casefold() == category.casefold() for ref in sources):
            raise ValueError("Эта категория уже добавлена в правило. Для повторной загрузки нажмите «Обновить».")
        file_based = False
        if category == "*":
            import geodata_panel
            database = geodata_panel.entries().get(source)
            if not database or not (database.get("file") or database.get("url")):
                raise ValueError("Выберите источник GeoDAT.")
            file_based = True
        elif source not in ("meta:geosite", "meta:geoip"):
            import geodata_panel
            database = geodata_panel.entries().get(source)
            if not database or database.get("kind") != "geodat":
                raise ValueError("Источник GeoDAT больше не найден.")
            file_based = True
        elif data.get("geo_kind", [""])[0] != source.split(":", 1)[1]:
            raise ValueError("Тип категории не совпадает с источником.")
        if category == "*" and database.get("url") and not database.get("file"):
            report("Скачивание источника GeoDAT")
            geodata_panel.handle({"operation": "refresh", "id": source, "token": geodata_panel.TOKEN},
                                 progress=report)
        rules, created_providers = geo_service_rules(source, category, file_based=file_based, report=report)
        previous = geo_inline_rules(entry)
        incoming = {key: set(previous.get(key, [])) | set(rules.get(key, [])) for key in GEO_INLINE_FIELDS}
        merge_geo_inline(entry, previous, incoming)
        entry["geo_sources"] = [*sources, {"id": source, "category": category, "file_based": bool(created_providers), "whole_file": category == "*"}]
        if created_providers:
            entry["geo_sets"] = [*entry.get("geo_sets", []), *created_providers]
            entry["geo_count"] = entry.get("geo_count", 0) + rules["geo_count"]
        if not existing:
            items.append(entry)
        checked_entry = entry
        operation = "Дополнено" if existing else "Создано"
        extra_message = f'{operation} правило «{entry["name"]}». Записей — {service_rule_count(entry)}.'

    elif action == "service_refresh_geodata":
        import geodata_panel
        index = int(data.get("index", ["-1"])[0])
        if not 0 <= index < len(items):
            raise ValueError("Правило не найдено.")
        entry = items[index]
        if entry.get("conditions"):
            raise ValueError("Добавьте GeoDAT в обычном режиме правила.")
        from geodata_service_files import remove_providers
        refresh_owner = scenario_owner(entry)
        scope = {"scenario": refresh_owner} if refresh_owner else {}
        sources = geo_sources(entry)
        if not sources:
            raise ValueError("У правила нет источников GeoDAT.")
        stage = ""
        def step(value):
            nonlocal stage
            stage = f"{category} · {value}"
            report(stage)
        refreshed = set()
        incoming = {key: set() for key in GEO_INLINE_FIELDS}
        total_file_rules = 0
        updated_sources = []
        try:
            for source in sources:
                sid, category = source["id"], source["category"]
                step("Проверка источника GeoDAT")
                if not sid.startswith("meta:"):
                    database = geodata_panel.entries().get(sid)
                    if not database or not (database.get("url") or database.get("file")):
                        raise ValueError("Источник GeoDAT больше не найден.")
                    if database.get("url") and sid not in refreshed and (database.get("file") or category == "*"):
                        step("Обновление локальной базы GeoDAT")
                        geodata_panel.handle({"operation": "refresh", "id": sid, "token": geodata_panel.TOKEN},
                                             progress=step, **scope)
                        refreshed.add(sid)
                rules, providers = geo_service_rules(sid, category, file_based=source.get("file_based", False),
                                                      report=step, **scope)
                created_providers.extend(providers)
                total_file_rules += rules.get("geo_count", 0)
                reference = {**source, "file_based": bool(providers)}
                if scenario_owner(entry):
                    reference["source_file"] = geodata_panel.entries().get(sid, {}).get("file")
                updated_sources.append(reference)
                for key in GEO_INLINE_FIELDS:
                    incoming[key].update(rules.get(key, []))
        except Exception as error:
            remove_providers(created_providers)
            raise RuntimeError(f"Этап «{stage}». {error}") from error
        merge_geo_inline(entry, geo_inline_rules(entry), incoming)
        removed_providers = entry.pop("geo_sets", [])
        entry.pop("geo_count", None)
        entry["geo_sources"] = updated_sources
        if created_providers:
            entry.update(geo_sets=created_providers, geo_count=total_file_rules)
        checked_entry = entry
        extra_message = f'Правило «{entry["name"]}» обновлено. Записей — {service_rule_count(entry)}.'

    elif action == "service_catalog_import":
        selected = list(dict.fromkeys(data.get("catalog_service", [])))
        target = data.get("catalog_target", ["SELECTOR"])[0].strip()
        if not selected:
            raise ValueError("Выберите правила для загрузки")
        if len(selected) > 20:
            raise ValueError("За один раз можно загрузить не более 20 правил")
        if target not in route_targets():
            raise ValueError("Недопустимая группа маршрутизации")
        catalog_data = fetch_source_catalog()
        catalog = {item["name"]: item for item in catalog_data["services"]}
        existing = {item.get("source_service") for item in items if item.get("source_repo") == SOURCE_REPO}
        imported, skipped = [], []
        used_names = {str(item.get("name", "")).casefold() for item in items}
        for slug in selected:
            if slug not in catalog:
                raise ValueError("Список больше не найден в каталоге: " + slug)
            if slug in existing:
                skipped.append(slug)
                continue
            suffix_domains, exact_domains, keyword_domains, regex_domains = fetch_source_domains(slug, catalog)
            if not (suffix_domains or exact_domains or keyword_domains or regex_domains):
                raise ValueError("В списке нет поддерживаемых доменных правил: " + slug)
            display_name = source_display_name(slug)
            if display_name.casefold() in used_names:
                display_name = (display_name + " (v2fly)")[:100]
            items.append({
                "name": display_name,
                "target": target,
                "domains": sorted(suffix_domains),
                "exact_domains": sorted(exact_domains),
                "keyword_domains": sorted(keyword_domains),
                "regex_domains": sorted(regex_domains),
                "enabled": True,
                "routeros_export": False,
                "source_repo": SOURCE_REPO,
                "source_service": slug,
                "source_sha": catalog[slug].get("sha", "")
            })
            existing.add(slug)
            used_names.add(display_name.casefold())
            imported.append(f"{slug} ({len(suffix_domains) + len(exact_domains) + len(keyword_domains) + len(regex_domains)} правил)")
        if not imported:
            raise ValueError("Выбранные правила уже добавлены; обновите их в таблице ниже")
        extra_message = "Добавлены и включены: " + ", ".join(imported)
        if skipped:
            extra_message += "; уже были добавлены: " + ", ".join(skipped)

    elif action == "service_update_source":
        index = int(data.get("index", ["-1"])[0])
        if index < 0 or index >= len(items):
            raise ValueError("Правило не найдено")
        entry = items[index]
        slug = entry.get("source_service", "")
        if entry.get("source_repo") != SOURCE_REPO or not slug:
            raise ValueError("Правило не связано с каталогом GitHub")
        report("Проверка обновлений в каталоге GitHub")
        catalog_data = fetch_source_catalog(refresh=True)
        catalog = {item["name"]: item for item in catalog_data["services"]}
        if slug not in catalog:
            raise ValueError("Список удалён из каталога GitHub: " + slug)
        report("Загрузка правил «" + slug + "»")
        suffix_domains, exact_domains, keyword_domains, regex_domains = fetch_source_domains(slug, catalog)
        if not (suffix_domains or exact_domains or keyword_domains or regex_domains):
            raise ValueError("В списке нет поддерживаемых доменных правил: " + slug)
        entry["domains"] = sorted(suffix_domains)
        entry["exact_domains"] = sorted(exact_domains)
        entry["keyword_domains"] = sorted(keyword_domains)
        entry["regex_domains"] = sorted(regex_domains)
        entry["source_sha"] = catalog[slug].get("sha", "")
        extra_message = "Обновлён из GitHub: " + slug

    elif action == "service_reorder":
        scoped = service_rows(items)
        scoped_objects = {id(item) for item in scoped}
        current = [item.get("id") or "name:" + item["name"] for item in scoped]
        try:
            baseline = json.loads(data.get("order_before", [""])[0])
            requested = json.loads(data.get("order", [""])[0])
        except (ValueError, TypeError):
            raise ValueError("Некорректный порядок правил") from None
        if baseline != current:
            raise ValueError("Список правил уже изменён. Обновите страницу и повторите перестановку.")
        if (not isinstance(requested, list) or not all(isinstance(key, str) for key in requested)
                or len(requested) != len(current) or set(requested) != set(current)):
            raise ValueError("Порядок должен содержать каждое правило ровно один раз")
        if requested == current:
            return "Порядок правил уже актуален."
        by_id = dict(zip(current, scoped))
        shared = sum(scenario_owner(item) is None for item in scoped)
        if any(scenario_owner(by_id[key]) is not None for key in requested[:shared]):
            raise ValueError("Общие правила должны идти перед правилами сценария.")
        ordered = iter(by_id[key] for key in requested)
        items = [next(ordered) if id(item) in scoped_objects else item for item in items]
        extra_message = "Новый порядок правил применён."

    elif action in ("service_toggle", "service_delete", "service_set_target", "service_move", "service_routeros_export"):
        index = int(data.get("index", ["-1"])[0])
        if index < 0 or index >= len(items):
            raise ValueError("Правило не найдено")
        if action == "service_move":
            direction = data.get("direction", [""])[0]
            if direction not in {"up", "down"}:
                raise ValueError("Недопустимое направление перемещения")
            move_owner = scenario_owner(items[index])
            positions = [pos for pos, item in enumerate(items) if scenario_owner(item) == move_owner]
            position = positions.index(index)
            adjacent = position + (-1 if direction == "up" else 1)
            if not 0 <= adjacent < len(positions):
                return "Правило уже находится в крайней позиции."
            destination = positions[adjacent]
            items[index], items[destination] = items[destination], items[index]
            extra_message = f"Правило перемещено на позицию {adjacent + 1}."
        elif action == "service_delete":
            deleted = items.pop(index)
            removed_providers = deleted.get("geo_sets", [])
            if owner and not deleted.get("scenario_custom"):
                from routing_panel import read_settings, write_settings
                settings = read_settings()
                profile = settings.setdefault("scenario_profiles", {}).setdefault(owner, {})
                rules = set(profile.get("removed_rules", ()))
                rules.add(deleted.get("scenario_rule", deleted["name"].casefold()))
                profile["removed_rules"] = sorted(rules)
                write_settings(settings)
        elif action == "service_set_target":
            target = data.get("target", ["SELECTOR"])[0] or "SELECTOR"
            if target not in route_targets():
                raise ValueError("Недопустимая группа маршрутизации")
            items[index]["target"] = target
            checked_entry = items[index]
        elif action == "service_routeros_export":
            from service_network_policy import set_routeros_export

            set_routeros_export(items[index], data.get("export_routeros", [""])[0])
        else:
            items[index]["enabled"] = not bool(items[index].get("enabled", True))
            if items[index]["enabled"]:
                checked_entry = items[index]
    else:
        raise ValueError("Unknown action")

    from geodata_service_files import remove_providers
    try:
        if checked_entry is not None:
            from routing_panel import read_settings
            from service_network_policy import (
                ROUTEROS_RULE_LIMIT, require_rule_target, requires_container, rule_network_count, set_routeros_export,
            )

            has_pending_sources = checked_entry.get("scenario_deferred") and geo_sources(checked_entry)
            if (action == "service_save" and not service_rule_count(checked_entry)
                    and not checked_entry.get("geo_sets") and not has_pending_sources):
                raise ValueError("Добавьте домен, IPv4-сеть, файл или категорию GeoDAT либо протокол и порты.")
            if action == "service_geodata_import" and requires_container(checked_entry):
                checked_entry["target"] = target
            require_rule_target(checked_entry, read_settings()["main_proxy"])
            if checked_entry.get("conditions"):
                pass  # The legacy export preference applies only in ordinary mode.
            elif checked_entry.get("port_matches"):
                checked_entry["routeros_export"] = False
            elif action == "service_save" and "export_routeros" in data:
                set_routeros_export(checked_entry, data["export_routeros"][0])
            elif checked_entry.get("routeros_export") is True and rule_network_count(checked_entry) >= ROUTEROS_RULE_LIMIT:
                checked_entry["routeros_export"] = False
        if action == "service_refresh_geodata":
            report("Применение правил Mihomo")
        elif action == "service_update_source":
            report("Сохранение обновлённого правила")
        message = apply_services(items, original, extra_message)
    except Exception as error:
        remove_providers(created_providers)
        if action == "service_refresh_geodata":
            raise RuntimeError(f"Этап «Применение правил Mihomo». {error}") from error
        raise
    if action == "service_refresh_geodata" and after_commit is not None:
        after_commit(lambda: remove_providers(removed_providers))
    else:
        remove_providers(removed_providers)
    return message


def apply_services(items, original, extra_message):
    write_services(items)
    from configuration_draft import staging
    if staging(): return "Правило сохранено в черновик. " + extra_message
    result = subprocess.run(
        ["python3", BUILDER],
        capture_output=True, text=True, timeout=BUILDER_TIMEOUT
    )
    if result.returncode:
        write_services(original)
        subprocess.run(
            ["python3", BUILDER],
            capture_output=True, text=True, timeout=BUILDER_TIMEOUT
        )
        raise RuntimeError(
            (result.stderr or result.stdout or "Builder failed").strip()
        )

    domain_result = subprocess.run(
        [DOMAIN_BUILDER, "--overlays"], capture_output=True, text=True, timeout=30
    )
    if domain_result.returncode:
        write_services(original)
        subprocess.run(
            ["python3", BUILDER],
            capture_output=True, text=True, timeout=BUILDER_TIMEOUT
        )
        domain_rollback = subprocess.run(
            [DOMAIN_BUILDER, "--overlays"], capture_output=True, text=True, timeout=30
        )
        message = (domain_result.stderr or domain_result.stdout or "Domain provider build failed").strip()
        if domain_rollback.returncode:
            message += "; domain provider rollback failed: " + (domain_rollback.stderr or domain_rollback.stdout or "unknown error").strip()
        raise RuntimeError(message)

    apply_result = subprocess.run(
        ["python3", os.path.join(BASE, "apply-service-routes.py")],
        capture_output=True, text=True, timeout=60
    )
    if apply_result.returncode:
        write_services(original)
        rollback = subprocess.run(
            ["python3", BUILDER],
            capture_output=True, text=True, timeout=BUILDER_TIMEOUT
        )
        domain_rollback = subprocess.run(
            [DOMAIN_BUILDER, "--overlays"], capture_output=True, text=True, timeout=30
        )
        message = (
            apply_result.stderr or apply_result.stdout
            or "Live apply failed"
        ).strip()
        if rollback.returncode:
            message += "; template rollback failed: " + (
                rollback.stderr or rollback.stdout or "unknown error"
            ).strip()
        if domain_rollback.returncode:
            message += "; domain provider rollback failed: " + (
                domain_rollback.stderr or domain_rollback.stdout or "unknown error"
            ).strip()
        raise RuntimeError(message)

    messages = [
        (result.stdout or "").strip(),
        (domain_result.stdout or "").strip(),
        (apply_result.stdout or "").strip()
    ]
    if extra_message:
        messages.append(extra_message)
    return "\n".join(message for message in messages if message)

def render_geo_file_picker(current, available):
    refs = geo_sources(current)
    selected = {ref["id"] for ref in refs if ref["category"] == "*"}
    sources = dict(available)
    for sid in selected:
        sources.setdefault(sid, {})
    choices = []
    for sid, source in sources.items():
        name = esc(source.get("name") or sid)
        checked = ' checked' if sid in selected else ''
        if not source:
            kind = _ui('Источник недоступен')
        else:
            kind = {"ipcidr": "IP", "domain": "Domain"}.get(source.get("behavior"), "GeoDAT")
            kind += " · " + _ui("Локальный файл" if source.get("file") else "Ссылка")
        choices.append(
            '<label class="rule-geo-choice">'
            f'<input type="checkbox" value="{esc(sid)}" data-label="{name}"{checked}>'
            f'<span>{name}<small>{esc(kind)}</small></span></label>'
        )
    empty = _ui("Файлы не выбраны")
    remove = _ui("Убрать из правила")
    fields = ''.join(
        f'<input type="hidden" name="geo_file" value="{esc(sid)}" data-label="{esc(sources[sid].get("name") or sid)}">'
        for sid in sources if sid in selected
    )
    row = (
        '<div class="rule-geo-row"><strong>GeoDAT</strong>'
        f'<div id="rule-geo-summary" aria-live="polite" data-empty="{esc(empty)}" data-remove="{esc(remove)}">'
        + esc(empty) + '</div>'
        + _ui('<button type="button" id="rule-geo-open" aria-haspopup="dialog">Выбрать</button></div>')
        + '<input type="hidden" name="geo_files_present" value="1">'
        + '<div id="rule-geo-fields">' + fields + '</div>'
    )
    items = ''.join(choices) or _ui('<p>На вкладке GeoDAT добавьте файл .dat или .mrs либо ссылку на него.</p>')
    dialog = (
        _ui('<dialog class="rule-geo-picker" id="rule-geo-picker" aria-labelledby="rule-geo-heading">'
            '<h3 id="rule-geo-heading">Файлы GeoDAT</h3>')
        + '<div class="rule-geo-options">' + items + '</div>'
        + _ui('<div class="rule-geo-actions"><button type="button" id="rule-geo-cancel">Отмена</button>'
              '<button type="button" id="rule-geo-confirm">Подтвердить выбор</button></div></dialog>')
    )
    return row, dialog


def render_geo_category_picker(current, source_options, available):
    sources = dict(available)
    type_labels = {"meta:geosite": "GeoSite", "meta:geoip": "GeoIP"}
    fields = []
    for ref in geo_sources(current):
        sid, category = ref["id"], ref["category"]
        if category == "*":
            continue
        source_label = type_labels.get(sid) or sources.get(sid, {}).get("name") or sid
        value = esc(json.dumps([sid, category], ensure_ascii=False))
        label = esc(f"{category} · {source_label}")
        fields.append(f'<input type="hidden" name="geo_category_ref" value="{value}" data-label="{label}">')
    empty = esc(_ui("Категории не выбраны"))
    remove = esc(_ui("Убрать из правила"))
    row = (
        ('<div class="rule-index-row"' + (' hidden' if not source_options and not fields else '') + '>')
        + _ui('<label for="rule-index-query">Индекс GeoDAT</label>'
            '<input type="search" id="rule-index-query" maxlength="253" placeholder="Домен или категория"'
            ' aria-describedby="rule-index-query-status">'
            '<button type="button" id="rule-index-open" aria-haspopup="dialog">Найти</button>'
            '<p id="rule-index-query-status" role="status" hidden>Введите домен или категорию.</p>')
        + f'<div id="rule-index-summary" aria-live="polite" data-empty="{empty}" data-remove="{remove}"></div></div>'
        + '<input type="hidden" name="geo_categories_present" value="1">'
        + '<div id="rule-index-fields">' + ''.join(fields) + '</div>'
    )
    dialog = (
        _ui('<dialog class="rule-index-picker" id="rule-index-picker" aria-labelledby="rule-index-heading">'
            '<h3 id="rule-index-heading">Поиск категорий GeoDAT</h3>'
            '<form id="rule-index-search">'
            '<select name="source" aria-label="Источник GeoDAT" required>')
        + source_options + '</select>'
        + _ui('<input type="search" name="q" maxlength="253" aria-label="Домен или категория"'
              ' placeholder="Домен или категория" required><button type="submit">Найти</button></form>'
              '<p id="rule-index-status" role="status"></p><div id="rule-index-results"></div>'
              '<div class="rule-geo-actions"><button type="button" id="rule-index-cancel">Отмена</button>'
              '<button type="button" id="rule-index-confirm">Подтвердить выбор</button></div></dialog>')
    )
    return row, dialog


def rule_editor_scripts():
    assets = Path(__file__).parent
    scripts = (_ui((assets / name).read_text(encoding="utf-8"))
               for name in ("service_condition_editor.js", "rule_category_search.js", "rule_editor.js"))
    return "<script>" + "\n".join(scripts) + "</script>"


def render_condition_summary(tree):
    if not tree:
        return ""
    encoded = esc(json.dumps(tree, ensure_ascii=False))
    return f'<div data-service-condition-summary="{encoded}"></div>'


def render_rule_port_matches(current):
    def row(protocol, ports):
        options = "".join(
            f'<option value="{value}"{" selected" if value == protocol else ""}>{value.upper()}</option>'
            for value in ("tcp", "udp")
        )
        return (
            '<div class="rule-port-row">'
            f'<label>{_ui("Протокол")}<select name="port_protocol" required>{options}</select></label>'
            f'<label>{_ui("Порты назначения")}<input type="text" name="destination_ports"'
            f' value="{esc(ports)}" placeholder="80, 443, 8000-8050" autocomplete="off" spellcheck="false" required></label>'
            f'<button type="button" data-remove-rule-port aria-label="{esc(_ui("Удалить строку"))}">'
            f'{_ui("Удалить")}</button></div>'
        )

    rows = "".join(row(match["protocol"], match["ports"]) for match in current.get("port_matches", ()))
    return (
        f'<fieldset class="rule-port-options"><legend>{_ui("Протоколы и порты назначения")}</legend>'
        '<input type="hidden" name="port_matches_present" value="1">'
        f'<p class="hint">{_ui("В одной строке разделяйте порты запятыми, точками с запятой или пробелами.")} '
        f'{_ui("Достаточно совпадения с одной строкой. Если заданы домены, сети или GeoDAT, адрес тоже должен подходить.")}</p>'
        f'<div data-rule-port-rows>{rows}</div><template data-rule-port-template>{row("tcp", "")}</template>'
        f'<button type="button" data-add-rule-port>{_ui("Добавить протокол и порты")}</button></fieldset>'
    )


def render_services(params, targets=None, *, editor_only=False, profile_rules=None):
    from quick_scenarios import (
        pending_exception_rules, profile, scenario_id, scenario_kind, scenario_owner, scenario_sources,
        service_rows, source_key, sources_for,
    )
    from routing_panel import read_settings
    from scenario_panel import editor_link, scenario_name
    from service_network_policy import (
        EXPORT_LIMIT_MESSAGE, ROUTEROS_RULE_LIMIT, can_export, export_selected,
        has_domains, rule_network_count, vpn_target,
    )
    from transit_mode import capture_mode
    from vpn_balancers import order_routes, route_labels
    balancer_labels = route_labels()

    def route_label(target, item=None, ip_count=None):
        if target == "DIRECT" and item:
            if not has_domains(item):
                return _ui("Через RouterOS (DIRECT)")
            if not ip_count:
                return _ui("Без VPN через контейнер" if item.get("dns_answer") == "fake-ip" else "Реальный IP (DIRECT)")
        return balancer_labels.get(target, _ui(ROUTE_LABELS[target]) if target in ROUTE_LABELS else target)
    items = read_services()
    if targets is None:
        targets = route_targets()
    settings = read_settings()
    main_proxy = settings["main_proxy"]
    owner = params.get("owner_scenario", [""])[0] or None
    service_id = params.get("service_id", [""])[0]
    new_scenario = editor_only and owner == "new" and not service_id
    if owner and not new_scenario:
        from geodata_panel import entries
        scenario_id(owner)
        items.extend(pending_exception_rules(owner, items, entries(), settings))
    scenario_items = [] if new_scenario else service_rows(items, settings, scenario=owner)
    indices = {id(item): i for i, item in enumerate(items)}
    scoped_objects = {id(item) for item in scenario_items}
    indexed_items = [(indices[id(item)], item) for item in scenario_items]

    def target_options(values, selected, vpn_only=False, *, item=None, ip_count=None, compact=False):
        options = []
        for value in order_routes(dict.fromkeys(values), balancer_labels):
            vpn = vpn_target(value, main_proxy)
            unavailable = (vpn_only and not vpn) or (value == "DIRECT" and ip_count is not None and ip_count >= ROUTEROS_RULE_LIMIT)
            if unavailable and value != selected:
                continue
            flags = ' selected' if value == selected else ''
            label = route_label(value, item, ip_count)
            short = label.removesuffix(f" ({value})") if value in ROUTE_LABELS else label
            display = f' data-short-label="{esc(short)}"' if compact else ""
            if unavailable:
                options.append(f'<option value="" selected disabled{display}>{esc(label)}</option>')
            else:
                options.append(f'<option value="{esc(value)}" data-vpn="{int(vpn)}"{flags}{display}>{esc(label)}</option>')
        return "".join(options)

    def network_total(item):
        try:
            return rule_network_count(item)
        except (OSError, ValueError, subprocess.SubprocessError):
            return ROUTEROS_RULE_LIMIT + 1

    edit_index = -1
    try:
        edit_index = int(params.get("edit", ["-1"])[0])
    except (ValueError, TypeError):
        pass

    if service_id:
        matches=[i for i,item in indexed_items if item.get("id")==service_id or "name:"+str(item.get("name",""))==service_id]
        if len(matches)!=1:
            raise ValueError(_ui('Правило недоступно в выбранном сценарии.'))
        edit_index=matches[0]
    current = {}
    if 0 <= edit_index < len(items) and id(items[edit_index]) in scoped_objects:
        current = items[edit_index]
    if owner and current and scenario_owner(current) != owner:
        raise ValueError("Правило не принадлежит выбранному сценарию.")
    if editor_only and not (current or owner and not service_id):
        raise ValueError(_ui('Правило недоступно в выбранном сценарии.'))

    title = (
        _ui('Редактировать правило')
        if current else
        _ui('Создать правило')
    )
    name_value = esc(current.get("name", ""))
    domains = current.get("domains", [])
    if isinstance(domains, str):
        domains = [domains]
    exact_domains = current.get("exact_domains", [])
    if isinstance(exact_domains, str):
        exact_domains = [exact_domains]
    keyword_domains = current.get("keyword_domains", [])
    regex_domains = current.get("regex_domains", [])
    if isinstance(keyword_domains, str):
        keyword_domains = [keyword_domains]
    if isinstance(regex_domains, str):
        regex_domains = [regex_domains]
    domains_value = esc("\n".join(list(domains) + list(current.get("networks", [])) + ["full:" + d for d in exact_domains] + ["keyword:" + d for d in keyword_domains] + ["regexp:" + d for d in regex_domains]))
    selected_target = current.get("target") or "SELECTOR"
    capture = capture_mode(check_networks=False)
    export_checked = " checked" if export_selected(current, capture, network_total(current)) else ""

    options = target_options([selected_target, *targets], selected_target)
    selected_dns_answer = "fake-ip" if selected_target == "TRANSIT" else current.get("dns_answer", "auto")
    tree = current.get("conditions")
    is_advanced = bool(tree)
    condition_value = esc(json.dumps(tree, ensure_ascii=False))
    condition_modes = "".join(
        f'<option value="{mode}"{" selected" if selected == is_advanced else ""}>{_ui(title)}</option>'
        for mode, title, selected in (("simple", "Простые условия", False), ("advanced", "Составные условия", True))
    )
    port_qualified = bool(current.get("port_matches"))
    dns_hint = ("rule-dns-advanced-hint" if is_advanced else "rule-dns-port-hint" if port_qualified else "rule-dns-answer-hint")
    dns_options = "".join(
        f'<option value="{value}"{" selected" if value == selected_dns_answer else ""}>{esc(_ui(label))}</option>'
        for value, label in (("auto", "Автоматически"), ("fake-ip", "FakeIP"), ("real-ip", "Реальный IP"))
    )
    domain_sources = []
    scope = owner or (scenario_owner(current) if current else None)
    include_catalog = scope is None
    try:
        import geodata_panel
        available_sources = geodata_panel.entries()
        if scope:
            kind = scenario_kind(settings, scope)
            available_sources = scenario_sources(kind, available_sources)
            members = sources_for(scope, available_sources, items, settings)
            include_catalog = "catalog-index" in members
            names = profile(settings, scope).get("geodata", {}).get("names", {})
            available_sources = {sid: {**row, "name": names.get(source_key(kind, sid, available_sources), row.get("name") or sid)}
                                 for sid, row in available_sources.items() if sid in members}
        domain_sources = [
            (sid, source) for sid, source in available_sources.items()
            if source.get("file") or source.get("url")
        ]
    except (ImportError, OSError, ValueError):
        domain_sources = []
    from geodata_catalog import INDEX_DISABLED
    catalog_disabled = INDEX_DISABLED.exists()
    search_options = ''.join(
        f'<option value="{esc(sid)}">{esc(source.get("name") or sid)} · '
        f'{esc(_ui("Локальный файл" if source.get("file") else "Ссылка"))}</option>'
        for sid, source in domain_sources if source.get("kind") == "geodat" and not sid.startswith("preset-source:")
    )
    disabled_catalog = " disabled" if catalog_disabled else ""
    if include_catalog:
        search_options = f'<option value="meta"{disabled_catalog}>MetaCubeX · {esc(_ui("Индекс"))}</option>' + search_options
    geo_row, geo_dialog = render_geo_file_picker(current, domain_sources)
    index_row, index_dialog = render_geo_category_picker(current, search_options, domain_sources)
    rule_id = esc(current.get("id") or ("name:" + current["name"] if current else ""))
    return_params = {"tab": "services"}
    if owner:
        return_params = {"tab": "scenarios", "edit": owner}
    for key in ("wizard_embed", "service_domain"):
        if value := params.get(key, [""])[0]:
            return_params[key] = value
    return_url = esc("/?" + urlencode(return_params))
    editor = (
        f'<dialog id="service-editor" class="rule-editor-dialog" aria-labelledby="rule-editor-heading"'
        + ('' if editor_only else f' data-return-url="{return_url}"')
        + (' data-editing' if current or owner else '') + f'><h2 id="rule-editor-heading">{title}</h2>'
        '<form method="post" id="rule-editor-form">'
        '<input type="hidden" name="action" value="service_save">'
        f'<input type="hidden" name="index" value="{edit_index if current else -1}">'
        f'<input type="hidden" name="service_id" value="{rule_id}">'
        + (f'<input type="hidden" name="owner_scenario" value="{esc(scope)}">' if scope else '')
        + _ui('<label for="rule-editor-name">Название правила</label>')
        + f'<input id="rule-editor-name" name="name" maxlength="100" required value="{name_value}"'
          f' placeholder="{esc(_ui("Имя, например YouTube"))}">'
        + _ui('<label for="rule-condition-mode">Условия правила</label>')
        + f'<select id="rule-condition-mode">{condition_modes}</select>'
        + f'<input type="hidden" name="conditions" value="{condition_value}">'
        + f'<div data-rule-advanced-conditions{"" if is_advanced else " hidden"}>'
        + _ui('<p class="hint">В этой форме используются составные условия. Простые условия сохраняются для возврата.</p>')
        + '<div data-rule-condition-editor class="service-condition-editor"></div><p data-rule-condition-error role="alert"></p></div>'
        + f'<fieldset data-rule-simple-conditions aria-label="{_ui("Простые условия")}"{" hidden disabled" if is_advanced else ""}>'
        + geo_row + index_row
        + _ui('<label for="rule-editor-domains">Домены и IPv4-сети. Разделяйте записи точкой с запятой или новой строкой.</label>')
        + '<textarea id="rule-editor-domains" name="domains" placeholder="youtube.com; googlevideo.com&#10;8.8.4.0/24">'
        + domains_value + '</textarea>'
        + render_rule_port_matches(current)
        + '</fieldset>'
        + _ui('<div class="rule-routing-header"><label for="rule-editor-target">Маршрутизация</label>'
              '<label class="rule-export-option" title="Только для IP/Network">')
        + f'<input type="checkbox" id="rule-routeros-export" name="export_routeros" value="1"{export_checked}'
          f'{" disabled" if is_advanced else ""}>'
        + _ui('Передать сети в RouterOS</label></div>'
              '<input type="hidden" name="export_routeros" value="0">'
              '<select id="rule-editor-target" name="target" aria-label="Маршрут правила" required>')
        + options + '</select>'
        + _ui('<label for="service-dns-answer">DNS-ответ для доменов</label>')
        + f'<select id="service-dns-answer" name="dns_answer" aria-describedby="{dns_hint}"'
          f'{" disabled" if is_advanced or port_qualified else ""}>'
        + dns_options + '</select>'
        + f'<p class="hint" id="rule-dns-answer-hint"{" hidden" if is_advanced or port_qualified else ""}>'
          f'{_ui("Транзит всегда использует FakeIP для доменов.")}</p>'
        + f'<p class="hint" id="rule-dns-port-hint"{"" if port_qualified and not is_advanced else " hidden"}>'
          f'{_ui("Для правила с портами используется DNS сценария.")}</p>'
        + f'<p class="hint" id="rule-dns-advanced-hint"{"" if is_advanced else " hidden"}>'
          f'{_ui("Для составных условий используется DNS сценария.")}</p>'
        + _ui('<div class="rule-editor-actions"><button type="button" id="rule-editor-cancel">Отмена</button>'
              '<button type="submit">Сохранить</button></div></form></dialog>')
        + geo_dialog + index_dialog
    )
    if editor_only:
        return editor
    editor += rule_editor_scripts()

    lookup = params.get("service_domain", [""])[0].strip()
    profile_before = profile_after = native_heading = ""
    order_offset = 0
    search_label = _ui("Найти правило")
    rules_hint = _ui('<p class="hint">Правила проверяются сверху вниз. Первое совпавшее включённое правило выбирает действие. '
                     'PASS продолжает проверку. Новое правило добавляется в конец.</p>')
    if profile_rules and profile_rules["state"] is not None:
        from vpn_provider_scenario_ui import primary_rules_table

        rules_hint, profile_before, profile_after, order_offset = primary_rules_table(
            native_count=len(indexed_items), searching=bool(lookup), **profile_rules)
        leaving = profile_rules.get("leaving", False)
        title = _ui("Правила сценария из черновика" if leaving else "Правила основной конфигурации")
        if not settings.get("services_enabled", True):
            title += " · " + _ui("Отключено")
        native_heading = f'<tr class="rule-section"><th colspan="7" scope="rowgroup">{title}</th></tr>'
        if not leaving:
            search_label = _ui("Найти в основных правилах")
            rules_hint += _ui('<p class="hint">Для сетевых правил учитываются метрика и длина префикса.</p>')

    lookup_error = ""
    visible_items = None
    if lookup:
        try:
            if not SERVICE_LOOKUP_LOCK.acquire(blocking=False):
                raise ValueError(_ui('Поиск уже выполняется.'))
            try:
                visible_items = {id(item) for item in matching_services(scenario_items, lookup)}
            finally:
                SERVICE_LOOKUP_LOCK.release()
        except ValueError as error:
            lookup_error = f'<p role="alert">{esc(_ui_message(error))}</p>'
            visible_items = set()
        except (OSError, subprocess.SubprocessError):
            lookup_error = _ui('<p role="alert">Не удалось выполнить поиск. Проверьте доступность файлов наборов.</p>')
            visible_items = set()
    rows = []
    for position, (i, item) in enumerate(indexed_items, order_offset + 1):
        if visible_items is not None and id(item) not in visible_items:
            continue
        total = service_rule_count(item)
        name = esc(item["name"])
        summary = render_condition_summary(item.get("conditions"))
        count_label = "—" if item.get("geo_sets") and "geo_count" not in item else f"{total:,}".replace(",", "\u202f")
        target = item.get("target", "SELECTOR")
        ip_count = network_total(item)
        exported = export_selected(item, capture, ip_count)
        if managed := scenario_owner(item):
            ident = esc(item.get("id") or "name:" + item["name"])
            link = editor_link(managed, scenario_name(settings, managed))
            label = route_label(target, item, ip_count)
            export_status = _ui("Вкл." if exported else "Выкл.") if ip_count else "—"
            rows.append(
                f'<tr data-rule-id="{ident}" data-rule-scope="scenario">'
                f'<td><div class="rule-order"><span>{position}</span></div></td><td>{name}{summary}</td><td>{count_label}</td>'
                f'<td>{esc(label)}</td><td>{export_status}</td><td colspan="2" class="scenario-managed-rule">{link}</td></tr>'
            )
            continue
        move_buttons = "".join(
            f'<button type="button" data-rule-move="{direction}" aria-label="{label}">{arrow}</button>'
            for direction, label, arrow in (
                ("up", _ui('Переместить выше'), "↑"),
                ("down", _ui('Переместить ниже'), "↓"),
            )
        )
        selection = target_options([target, *targets], target, not item.get("quick_scenario") and ip_count > ROUTEROS_RULE_LIMIT,
                                   item=item, ip_count=ip_count, compact=True)
        export_button = "—"
        if ip_count and target == "DIRECT" and not item.get("quick_scenario"):
            export_button = _ui('<span title="Сети направляются через RouterOS">RouterOS</span>')
        elif ip_count:
            on = exported
            value = "0" if on else "1"
            label = _ui("Вкл.") if on else _ui("Выкл.")
            title = _ui("Экспорт IPv4-сетей в RouterOS") if can_export(item, ip_count) else _ui(EXPORT_LIMIT_MESSAGE)
            flags = "" if can_export(item, ip_count) else " disabled"
            service_id = esc(item.get("id") or "name:" + item["name"])
            export_button = f'''<form method="post">
<input type="hidden" name="action" value="service_routeros_export">
<input type="hidden" name="index" value="{i}">
<input type="hidden" name="service_id" value="{service_id}">
<input type="hidden" name="export_routeros" value="{value}">
<button type="submit" class="rule-routeros-export" aria-pressed="{str(bool(on)).lower()}"
 title="{esc(title)}" aria-label="{esc(title)} · {esc(item["name"])}"{flags}>{label}</button></form>'''
        target_form = ''.join(('<form method="post" class="service-route-form"><input type="hidden" name="action" value="service_set_target">\n<input type="hidden" name="index" value="', f'{i}', '"><input type="hidden" name="service_id" value="', f"{esc(item.get('id') or 'name:' + str(item.get('name', '')))}", _ui('">\n<select name="target" aria-label="Группа правила '), f"{esc(item.get('name', ''))}", '" onchange="this.form.requestSubmit()">', f'{selection}', '</select><span class="rule-group-label" aria-hidden="true"></span></form>'))
        enabled = bool(item.get("enabled", True))
        status_label = _ui('Включено') if enabled else _ui('Отключено')
        state = "state-on" if enabled else "state-off"
        status_button = f'''<form method="post">
<input type="hidden" name="action" value="service_toggle">
<input type="hidden" name="index" value="{i}">
<input type="hidden" name="service_id" value="{esc(item.get('id') or 'name:' + item['name'])}">
<button type="submit" class="rule-toggle state-toggle {state}" aria-pressed="{str(enabled).lower()}"
 data-rule-enabled="{int(enabled)}"><span>{status_label}</span></button></form>'''
        source_update = _ui('<button type="button" disabled>Обновить</button>')
        if geo_sources(item):
            source_update = ''.join(('<form method="post"><input type="hidden" name="action" value="service_refresh_geodata">\n<input type="hidden" name="index" value="', f'{i}', '"><input type="hidden" name="service_id" value="', f"{esc(item.get('id') or 'name:' + str(item.get('name', '')))}", _ui('">\n<button type="submit">Обновить</button></form>')))
        elif item.get("source_repo") == SOURCE_REPO and item.get("source_service"):
            source_update = ''.join(('<form method="post"><input type="hidden" name="action" value="service_update_source"><input type="hidden" name="index" value="', f'{i}', '"><input type="hidden" name="service_id" value="', f"{esc(item.get('id') or 'name:' + str(item.get('name', '')))}", _ui('"><button type="submit">Обновить</button></form>')))
        edit_label = esc(_ui("Редактировать правило"))
        name_link = (f'<a class="rule-name-link" href="{esc(service_edit_url(item))}" '
                     f'title="{name}" aria-label="{edit_label} · {name}">{name}</a>{summary}')
        rows.append(''.join(('\n<tr data-rule-id="', f"{esc(item.get('id') or 'name:' + item['name'])}", '" data-rule-scope="shared">\n<td><div class="rule-order"><span>', f'{position}', '</span>', f'{move_buttons}', '</div></td>\n<td>', name_link, '</td>\n<td>', f'{count_label}', '</td>\n<td>', f'{target_form}', '</td>\n<td>', export_button, '</td>\n<td>', f'{status_button}', '</td>\n<td class="actions"><div class="service-row-actions">\n', source_update, _ui('\n<form method="post" onsubmit="return confirm(\'Подтвердить удаление?\')">\n<input type="hidden" name="action" value="service_delete">\n<input type="hidden" name="index" value="'), f'{i}', '"><input type="hidden" name="service_id" value="', f"{esc(item.get('id') or 'name:' + str(item.get('name', '')))}", _ui('">\n<button type="submit" class="danger">Удалить</button></form>\n</div></td></tr>'))))

    table_rows = "\n".join(rows) or (
        _ui('<tr><td colspan="7">Совпадений нет.</td></tr>') if lookup and not lookup_error else "" if lookup else
        _ui('<tr><td colspan="7">Нет правил. Добавьте первое правило.</td></tr>')
    )

    return ''.join((_ui('<!doctype html>\n<html lang="ru"><meta charset="utf-8">\n<meta name="viewport" content="width=device-width,initial-scale=1">\n<title>Mihomo Control — Правила</title>\n<style>\nbody{font:15px system-ui,sans-serif;max-width:1200px;margin:28px auto;padding:0 16px;background:#f5f7fa;color:#182230}\nh1,h2{margin-top:0} .panel{background:white;border:1px solid #dce2ea;border-radius:12px;padding:18px;margin:16px 0}\ninput,textarea,select,button{font:inherit;padding:9px;border:1px solid #b9c4d2;border-radius:7px;box-sizing:border-box}\ninput,textarea,select{width:100%;margin:5px 0 14px} textarea{min-height:110px}\nbutton{cursor:pointer;background:#e8eef7} .danger{color:#9b1c1c}\n.catalog-service-list{display:grid;grid-template-columns:repeat(auto-fit,minmax(230px,1fr));gap:6px;margin:12px 0}\n.catalog-service{display:flex;align-items:center;gap:9px;padding:8px;border:1px solid #e1e6ed;border-radius:7px;cursor:pointer}\n.catalog-service input{width:auto;margin:0;flex:none}.catalog-service span{display:flex;flex-direction:column;min-width:0}\n.catalog-service small{color:#657184;overflow-wrap:anywhere}.catalog-import-form select{max-width:420px}\n.catalog-error{color:#a52222}\ntable{width:100%;border-collapse:collapse} th,td{padding:10px;border-bottom:1px solid #e1e6ed;text-align:left;vertical-align:middle}\n.reset-button,.action-button{display:inline-block;font:inherit;padding:9px 12px;\nborder:1px solid #aab4c4;border-radius:8px;background:#eef1f6;color:#182033 !important;\ntext-decoration:none;line-height:1.2;vertical-align:middle}\n.reset-button:hover,.action-button:hover{background:#e0e7f1}\n.actions{vertical-align:middle}\n.actions form{display:inline-block;vertical-align:middle;margin:4px}\n.actions a{margin:4px}\n.actions form{display:inline-block;margin:4px} .hint{color:#4d5a6b} a{color:#185abc}\n\n@media(prefers-color-scheme:dark){\n.reset-button,.action-button{background:#252d3b;color:#edf1fa !important;border-color:#465168}\n.reset-button:hover,.action-button:hover{background:#303b4d}\n}\n</style>'), editor, _ui('<div class="panel"><div class="configured-services-header"><h2>Правила</h2>\n<div class="rules-toolbar">\n<button type="button" id="rule-editor-open" aria-haspopup="dialog">Создать правило</button>\n<form method="get" class="service-domain-search">\n<input type="hidden" name="tab" value="services">\n<input type="search" name="service_domain" maxlength="253" aria-label="Домен, часть домена или IP в настроенных правилах" value="'), f'{esc(lookup)}', _ui('" placeholder="Домен или IP" required>\n<button type="submit">') + search_label + '</button>\n', f"""{(_ui('<a class="reset-button" href="/?tab=services">Сбросить поиск</a>') if lookup else '')}""", '\n</form>\n', _ui('<form method="post" id="rule-order-form">\n<input type="hidden" name="action" value="service_reorder">\n<input type="hidden" name="order_before" value="'), f"{esc(json.dumps([item.get('id') or 'name:' + item['name'] for item in scenario_items]))}", _ui('">\n<input type="hidden" name="order">\n<button type="submit" hidden id="rule-order-apply" disabled>Применить</button>\n<button type="button" hidden id="rule-order-cancel" disabled>Отмена</button>\n</form>\n</div></div>\n'), lookup_error, rules_hint, _ui('\n<table class="configured-services"><thead><tr><th>Порядок</th><th>Правило</th><th>Записей</th><th>Группа</th><th>RouterOS</th><th>Состояние</th><th>Действия</th></tr></thead>\n'), profile_before, f'<tbody id="configured-native-rules" data-order-offset="{order_offset}">', native_heading, table_rows, '</tbody>', profile_after, '</table></div>\n<style>\nbody .unified-main .configured-services-header{display:flex;align-items:center;flex-wrap:wrap;justify-content:space-between;gap:12px;margin-bottom:12px}\nbody .unified-main .configured-services-header h2{margin:0}\nbody .unified-main .rules-toolbar{display:flex;align-items:center;gap:12px;flex-wrap:wrap}\nbody .unified-main #rule-order-form{display:flex;align-items:center;gap:8px;margin:0}\nbody .unified-main #rule-order-form:not(:has(button:not([hidden]))){display:none}\nbody .unified-main #rule-order-apply{background:var(--ui-primary);border-color:var(--ui-primary);color:white}\nbody .unified-main .service-domain-search{display:flex;align-items:center;gap:8px;max-width:100%;margin:0}\nbody[data-page=services] .unified-main .panel form.service-domain-search > input[type=search]{flex:1 1 270px;width:270px;min-width:0;height:40px;margin:0}\nbody .unified-main .service-domain-search :is(button,.reset-button){flex:none;min-width:max-content;height:40px;white-space:nowrap}\nbody .unified-main .configured-services :is(th,td){padding:10px 12px}\nbody .unified-main .configured-services :is(th,td):nth-child(3){text-align:right;font-variant-numeric:tabular-nums;white-space:nowrap}\nbody .unified-main .rule-order{display:flex;align-items:center;gap:4px;font-variant-numeric:tabular-nums}\nbody .unified-main .rule-order button{padding:9px 6px;min-width:28px}\nbody .unified-main .rule-order span{min-width:16px}\nbody .unified-main .configured-services form{margin:0}\nbody[data-page=services] .unified-main .panel .configured-services .service-route-form > select{width:100%;min-width:210px;max-width:290px;height:40px;margin:0}\nbody .unified-main .configured-services .service-row-actions{display:flex;align-items:center;gap:8px;white-space:nowrap}\nbody .unified-main .configured-services .service-row-actions :is(form,.action-button){margin:0}\nbody .unified-main .configured-services .service-row-actions :is(button,.action-button){height:40px;white-space:nowrap}\nbody .unified-main .configured-services .rule-section th{background:var(--ui-surface-alt);text-align:left}\nbody .unified-main .configured-services .rule-section th>div,.profile-rule-leaving{display:flex;align-items:center;gap:8px;flex-wrap:wrap}\nbody .unified-main .configured-services .rule-section th>div{justify-content:space-between}\nbody .unified-main .configured-services .profile-rule-status{font-size:13px;font-weight:700;white-space:nowrap}\nbody .unified-main .configured-services .profile-rule-status.state-on{color:var(--ui-green)}\nbody .unified-main .configured-services .profile-rule-status.state-off{color:var(--ui-muted)}\n@media(max-width:520px){body .unified-main .service-domain-search:has(.reset-button){flex-wrap:wrap}}\n</style>\n<script>\n(()=>{\n const form=document.getElementById("rule-order-form");\n const body=document.getElementById("configured-native-rules");\n const orderOffset=Number(body.dataset.orderOffset);\n const baseline=JSON.parse(form.elements.order_before.value);\n const originalRows=[...body.querySelectorAll("tr[data-rule-id]")];\n const visibleSlots=originalRows.map(row=>baseline.indexOf(row.dataset.ruleId));\n const cancel=document.getElementById("rule-order-cancel"),apply=document.getElementById("rule-order-apply");\n function update(){\n  const rows=[...body.querySelectorAll("tr[data-rule-id]")],order=[...baseline];\n  rows.forEach((row,index)=>{\n   order[visibleSlots[index]]=row.dataset.ruleId;\n   row.querySelector(".rule-order span").textContent=String(orderOffset+visibleSlots[index]+1);\n   const up=row.querySelector(\'[data-rule-move="up"]\');if(up)up.disabled=rows[index-1]?.dataset.ruleScope!==row.dataset.ruleScope;\n   const down=row.querySelector(\'[data-rule-move="down"]\');if(down)down.disabled=rows[index+1]?.dataset.ruleScope!==row.dataset.ruleScope;\n  });\n  form.elements.order.value=JSON.stringify(order);\n  const changed=order.some((key,index)=>key!==baseline[index]);\n  cancel.disabled=apply.disabled=!changed;\n  if(changed)form.dataset.queueDirty="1";else delete form.dataset.queueDirty;\n }\n body.addEventListener("click",event=>{\n  const button=event.target.closest("[data-rule-move]");\n  if(!button||button.disabled)return;\n  const row=button.closest("tr");\n  if(button.dataset.ruleMove==="up"){if(row.previousElementSibling)body.insertBefore(row,row.previousElementSibling);}\n  else if(row.nextElementSibling)body.insertBefore(row.nextElementSibling,row);\n  update();\n  window.configurationDraft?.set("order",new URLSearchParams(new FormData(form)));\n });\n cancel.addEventListener("click",()=>{originalRows.forEach(row=>body.append(row));update();});\n update();\n})();\n</script>\n</html>'))
