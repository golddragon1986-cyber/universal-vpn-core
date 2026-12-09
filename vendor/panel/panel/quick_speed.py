"""Bounded HTTPS tests via an isolated loopback-only Mihomo listener."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager, nullcontext
import errno
import http.client
import json
import os
import re
import secrets
import select
import socket
import ssl
import subprocess
import tempfile
import threading
import time
from pathlib import Path

from dns_panel import receive, read_socks_address
from router_routes import ROOT

HOST = "speedtest.wtnet.de"
PATH = "/files/1000mb.rbin"
SAMPLE_LIMIT = 25 * 1024**2
SAMPLE_SECONDS = 6
IDLE_TIMEOUT = 2.5
CONNECT_TIMEOUT = 4
CONNECT_ATTEMPTS = 3
LOCK = threading.Lock()
RUN_LOCK = threading.Lock()
ACTIVE_RUN = None
RUN_ID = re.compile(r"[A-Za-z0-9_-]{20,128}")


class Canceled(Exception):
    pass


class Measurement:
    def __init__(self, token):
        self.token = token
        self.stopped = threading.Event()
        self.lock = threading.Lock()
        self.streams = set()

    def check(self):
        if self.stopped.is_set():
            raise Canceled()

    def register(self, stream):
        with self.lock:
            self.check()
            self.streams.add(stream)

    def release(self, stream):
        with self.lock:
            self.streams.discard(stream)

    def wrap(self, tls_context, stream):
        with self.lock:
            self.check()
            tls = tls_context.wrap_socket(stream, server_hostname=HOST, do_handshake_on_connect=False)
            self.streams.remove(stream)
            self.streams.add(tls)
        return tls

    def stop(self):
        with self.lock:
            self.stopped.set()
            for stream in self.streams:
                try:
                    socket.socket.shutdown(stream, socket.SHUT_RDWR)
                except OSError:
                    pass
                stream.close()


def _validate_run_id(run_id):
    if not isinstance(run_id, str) or not RUN_ID.fullmatch(run_id):
        raise ValueError("Некорректный идентификатор замера.")


def stop(run_id):
    _validate_run_id(run_id)
    with RUN_LOCK:
        if ACTIVE_RUN is None or not secrets.compare_digest(ACTIVE_RUN.token, run_id):
            return False
        ACTIVE_RUN.stop()
        return True


def scenario_config(settings, choices):
    from geodata_service_files import provider_file
    from quick_scenarios import VPN_EXCEPTIONS, fallback_target, outside_ru_suffix_rules, scenario_kind, scenario_owner, service_rows
    from service_network_policy import dns_answer
    from service_port_rules import port_rules, qualified_rules
    from service_rule_conditions import available, route_expression
    from service_routes_panel import read_services

    preset = scenario_kind(settings)
    selected = settings["main_proxy"]
    if selected not in choices and selected != "DIRECT":
        raise ValueError("Основной маршрут теста отсутствует в активном ядре")
    providers, rules = {}, []
    items = service_rows(read_services(), settings) if settings["services_enabled"] else []
    for index, row in enumerate(items):
        if not row.get("enabled", True) or row["target"] == "PASS":
            continue
        target = row["target"]
        owned = scenario_owner(row) is not None
        conditions = row.get("conditions")
        transport_rules = [] if conditions else port_rules(row.get("port_matches", []))
        if (not (conditions or transport_rules or owned)
                and target == "DIRECT" and dns_answer(row, target) != "fake-ip"):
            continue
        if target == "SELECTOR":
            target = selected
        elif target == "BLOCK":
            target = "REJECT"
        elif target not in choices and target not in {"DIRECT", "REJECT", "TRANSIT"}:
            target = "CHANNEL-" + target
        if conditions:
            if available(conditions):
                rules.append(route_expression(conditions, target))
            continue
        destinations, inline = [], []
        for provider in row.get("geo_sets", []):
            path, behavior, fmt = provider_file(provider)
            if not transport_rules and not owned and target == "DIRECT" and behavior == "ipcidr":
                continue
            providers[provider] = {"type": "file", "path": str(path), "behavior": behavior, "format": fmt}
            suffix = ",no-resolve" if behavior == "ipcidr" else ""
            if transport_rules:
                destinations.append(f"RULE-SET,{provider}{suffix}")
            else:
                rules.append(f"RULE-SET,{provider},{target}{suffix}")
        for field, rule in (("domains", "DOMAIN-SUFFIX"), ("exact_domains", "DOMAIN"),
                            ("keyword_domains", "DOMAIN-KEYWORD"), ("regex_domains", "DOMAIN-REGEX"),
                            ("networks", "IP-CIDR")):
            if not transport_rules and not owned and target == "DIRECT" and field == "networks":
                continue
            for value in row.get(field, []):
                suffix = ",no-resolve" if field == "networks" else ""
                if transport_rules:
                    inline.append(f"{rule},{value}{suffix}")
                else:
                    rules.append(f"{rule},{value},{target}{suffix}")
        if inline:
            provider = f"SERVICE-ORDER-{index}"
            providers[provider] = {"type": "inline", "behavior": "classical", "payload": list(dict.fromkeys(inline))}
            destinations.append(f"RULE-SET,{provider}")
        rules.extend(qualified_rules(transport_rules, destinations, target))
    if preset not in VPN_EXCEPTIONS | {"blocked", "all"}:
        template = (ROOT / "default_config_candidate.yaml").read_text(encoding="utf-8")
        for name in ("RU-BLOCKED", "RU-BLOCKED-LOCAL"):
            entry = re.search(r"(?ms)^  " + name + r":\n(.*?)(?=^  \S|^[a-z][a-z0-9-]*:|\Z)", template)
            if not entry:
                continue
            fields = dict(re.findall(r"(?m)^    (type|path|behavior|format):\s*([^\n]+)", entry[1]))
            if fields.get("type") == "file" and "path" in fields:
                providers[name] = fields
                rules.append(f"RULE-SET,{name},{selected}")
    if preset == "outside-ru" and not settings.get("outside_ru_geodata"):
        rules.extend(outside_ru_suffix_rules("TRANSIT"))
    fallback = fallback_target(settings, settings.get("quick_scenario") or "custom")
    rules.append("MATCH," + (selected if fallback == "SELECTOR" else fallback))
    return providers, rules


@contextmanager
def listener(route, scenario=None, *, vpn_only=False, node_dns=None, measurement=None):
    if route in {"DIRECT", "TRANSIT"}:
        yield None
        return
    if node_dns is None:
        from routing_panel import read_settings

        node_dns = read_settings().get("whitelist_node_dns")
    dns_config = ""
    if node_dns is not None:
        from dns_panel import whitelist_node_nameservers

        nameservers = whitelist_node_nameservers(node_dns)
        dns_config = "dns: " + json.dumps({"enable": True, **nameservers,
                                             "nameserver": nameservers["proxy-server-nameserver"]}) + "\n"
    text = (ROOT / "default_config_candidate.yaml").read_text(encoding="utf-8")
    with socket.socket() as port_probe:
        port_probe.bind(("127.0.0.1", 0))
        port = port_probe.getsockname()[1]
    sections = []
    for name in ("proxies", "proxy-providers", "proxy-groups"):
        section = re.search(r"(?ms)^" + name + r":.*?(?=^[a-z][a-z0-9-]*:|\Z)", text)
        if section:
            config_section = section.group().rstrip()
            if vpn_only and name == "proxy-groups":
                config_section = vpn_group_config(config_section)
            sections.append(config_section)
    if not sections:
        raise ValueError("Конфигурация VPN недоступна")
    inbound = {"name": "quick-speed", "type": "socks", "listen": "127.0.0.1", "port": port}
    providers, rules = scenario or ({}, ["MATCH,REJECT"])
    if scenario is None:
        inbound["proxy"] = route
    config = ("log-level: error\nmode: rule\nprofile: {store-selected: false, store-fake-ip: false}\n" + dns_config
              + "\n".join(sections) + "\nlisteners:\n  - " + json.dumps(inbound)
              + "\nrule-providers: " + json.dumps(providers) + "\nrules:\n"
              + "".join("  - " + json.dumps(rule) + "\n" for rule in rules))
    if measurement is not None:
        measurement.check()
    with tempfile.TemporaryDirectory(prefix=".wizard-speed-", dir=ROOT) as tmp:
        home = Path(tmp)
        if scenario is not None:
            from provider_priority import with_rule_features
            config = with_rule_features(config, rules, home=home)
        config_file = home / "config.yaml"
        config_file.write_text(config, encoding="utf-8")
        if measurement is not None:
            measurement.check()
        with tempfile.TemporaryFile() as log:
            process = subprocess.Popen(["mihomo", "-d", tmp, "-f", str(config_file)], stdout=log, stderr=log,
                                       env={**os.environ, "GOMEMLIMIT": "32MiB", "GOGC": "35", "SAFE_PATHS": str(ROOT)})
            try:
                deadline = time.monotonic() + 8
                while time.monotonic() < deadline:
                    if measurement is not None:
                        measurement.check()
                    if process.poll() is not None:
                        raise RuntimeError("Не удалось запустить изолированный тест VPN")
                    try:
                        with socket.create_connection(("127.0.0.1", port), timeout=.2):
                            break
                    except OSError:
                        if measurement is None:
                            time.sleep(.1)
                        else:
                            measurement.stopped.wait(.1)
                else:
                    raise RuntimeError("Тестовый SOCKS-порт не открылся")
                yield port
            finally:
                process.terminate()
                try:
                    process.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


def vpn_group_config(section):
    """Keep automatic DIRECT fallback out of the isolated VPN-only listener."""
    bypass = {"DIRECT", "TRANSIT"}
    section = re.sub(r"(?m)^(      - )(?:DIRECT|TRANSIT)$", r"\1REJECT", section)

    def replace_group(match):
        group = json.loads(match[1])
        proxies = group.get("proxies", [])
        if bypass.intersection(proxies):
            group["proxies"] = list(dict.fromkeys("REJECT" if name in bypass else name for name in proxies))
            return "  - " + json.dumps(group, ensure_ascii=False)
        return match[0]

    return re.sub(r"(?m)^  - (\{.*\})$", replace_group, section)


def connect_download(address, measurement):
    if measurement is None:
        return socket.create_connection(address, timeout=CONNECT_TIMEOUT)
    deadline = time.monotonic() + CONNECT_TIMEOUT
    last_error = OSError("Не найден адрес сервера теста")
    pending = {errno.EINPROGRESS, errno.EALREADY, errno.EWOULDBLOCK, errno.EINTR,
               getattr(errno, "WSAEWOULDBLOCK", 10035)}
    for family, kind, proto, _, endpoint in socket.getaddrinfo(*address, type=socket.SOCK_STREAM):
        measurement.check()
        stream = socket.socket(family, kind, proto)
        try:
            measurement.register(stream)
            stream.setblocking(False)
            status = stream.connect_ex(endpoint)
            while status in pending:
                measurement.check()
                left = deadline - time.monotonic()
                if left <= 0:
                    raise TimeoutError("Не удалось подключиться к серверу теста вовремя")
                _, writable, errors = select.select([], [stream], [stream], min(left, .1))
                if writable or errors:
                    status = stream.getsockopt(socket.SOL_SOCKET, socket.SO_ERROR)
            if status:
                raise OSError(status, os.strerror(status))
            measurement.check()
            stream.settimeout(CONNECT_TIMEOUT)
            return stream
        except (Canceled, OSError) as exc:
            measurement.release(stream)
            stream.close()
            if isinstance(exc, Canceled):
                raise
            last_error = exc
    raise last_error


def open_download(port, tls_context, measurement=None):
    stream = None
    stage = "TCP"
    try:
        address = ("127.0.0.1", port) if port is not None else (HOST, 443)
        stream = connect_download(address, measurement)
        if port is not None:
            stage = "SOCKS"
            stream.sendall(b"\x05\x01\x00")
            if receive(stream, 2) != b"\x05\x00":
                raise ValueError("Вход отклонил подключение")
            hostname = HOST.encode("ascii")
            stream.sendall(b"\x05\x01\x00\x03" + bytes([len(hostname)]) + hostname + b"\x01\xbb")
            if receive(stream, 3) != b"\x05\x00\x00":
                raise ValueError("VPN не подключился к серверу теста")
            read_socks_address(stream)
        stage = "TLS"
        if measurement is None:
            stream = tls_context.wrap_socket(stream, server_hostname=HOST)
        else:
            stream = measurement.wrap(tls_context, stream)
            stream.do_handshake()
        stage = "HTTP"
        connection = http.client.HTTPConnection(HOST)
        connection.sock = stream
        last_byte = SAMPLE_LIMIT - 1
        connection.request("GET", PATH, headers={
            "Range": f"bytes=0-{last_byte}",
            "Accept-Encoding": "identity",
        })
        response = connection.getresponse()
        if response.status != 206 or not response.getheader("Content-Range", "").startswith(f"bytes 0-{last_byte}/"):
            response.close()
            raise ValueError(f"Сервер не выдал запрошенный диапазон (HTTP {response.status})")
        return (stream, response), None
    except (Canceled, OSError, ValueError, http.client.HTTPException) as error:
        if stream is not None:
            if measurement is not None:
                measurement.release(stream)
            stream.close()
        return None, None if isinstance(error, Canceled) else f"{stage} — {error}"


def prepare_download(port, tls_context, measurement=None):
    errors = []
    for attempt in range(CONNECT_ATTEMPTS):
        if measurement is None:
            if attempt:
                time.sleep(0.25 * attempt)
        elif measurement.stopped.wait(0.25 * attempt):
            break
        download, error = open_download(port, tls_context, measurement)
        if download is not None:
            return download, errors
        if error is not None:
            errors.append(error)
    return None, errors


def sample_download(download, deadline):
    stream, response = download
    received = 0
    last_data = None
    error = None
    try:
        with stream, response:
            while received < SAMPLE_LIMIT:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    break
                stream.settimeout(min(IDLE_TIMEOUT, remaining))
                try:
                    chunk = response.read1(min(SAMPLE_LIMIT - received, 64 * 1024))
                except TimeoutError:
                    if time.monotonic() < deadline - 0.05:
                        error = "Поток перестал получать данные"
                    break
                if not chunk:
                    error = "Сервер закрыл поток до конца замера"
                    break
                received += len(chunk)
                last_data = time.monotonic()
    except (OSError, http.client.HTTPException) as exc:
        error = f"Ошибка передачи — {exc}"
    if error is None and received < SAMPLE_LIMIT and (last_data is None or deadline - last_data >= 1.5):
        error = "Поток не передавал данные к концу замера"
    return received, last_data, error


def measure_pass(port, streams, tls_context, *, measurement=None):
    with ThreadPoolExecutor(max_workers=streams) as pool:
        prepared = list(pool.map(lambda _: prepare_download(port, tls_context, measurement), range(streams)))
        opened = [download for download, _ in prepared if download is not None]
        retries = sum(len(errors) - (download is None) for download, errors in prepared)
        errors = [error for download, attempts in prepared if download is None for error in attempts]
        try:
            if measurement is not None:
                measurement.check()
            if len(opened) < streams:
                return {"mbps": None, "opened": len(opened), "completed": 0, "retries": retries,
                        "errors": list(dict.fromkeys(errors))}
            start = time.monotonic()
            deadline = start + SAMPLE_SECONDS
            samples = list(pool.map(lambda download: sample_download(download, deadline), opened))
            if measurement is not None:
                measurement.check()
        finally:
            for stream, response in opened:
                if measurement is not None:
                    measurement.release(stream)
                response.close()
                stream.close()

    completed = sum(error is None for _, _, error in samples)
    errors = [error for _, _, error in samples if error is not None]
    mbps = None
    if completed == streams:
        transferred = sum(received for received, _, _ in samples)
        elapsed = SAMPLE_SECONDS
        if all(received == SAMPLE_LIMIT for received, _, _ in samples):
            elapsed = max(last_data for _, last_data, _ in samples) - start
        mbps = round(transferred * 8 / 1_000_000 / elapsed, 1)
    return {"mbps": mbps, "opened": streams, "completed": completed, "retries": retries,
            "errors": list(dict.fromkeys(errors))}


def measure(requested, *, run_id=None):
    global ACTIVE_RUN
    from configuration_draft import preview
    from provider_priority import profile_for_route
    from routing_panel import global_info, read_settings
    from vpn_profile_runtime import manual_check

    measurement = None
    if run_id is not None:
        _validate_run_id(run_id)
        measurement = Measurement(run_id)
    if not LOCK.acquire(blocking=False):
        raise ValueError("Другой замер уже выполняется")
    route = requested
    results = []
    try:
        with RUN_LOCK:
            ACTIVE_RUN = measurement
        kwargs = {"measurement": measurement} if measurement is not None else {}
        choices = global_info().get("all", [])
        if measurement is not None:
            measurement.check()
        scenario = None
        with preview():
            settings = read_settings()
            if requested == "scenario":
                scenario = scenario_config(settings, choices)
            elif requested == "selected":
                route = settings["main_proxy"]
                if route not in {"DIRECT", "TRANSIT", "REJECT"} and route not in choices:
                    raise ValueError("Маршрут теста отсутствует в активном ядре")
            elif requested != "DIRECT" and not (requested.startswith("CHANNEL-") and requested in choices):
                raise ValueError("Недоступный маршрут замера")
        if route == "REJECT":
            raise ValueError("Сценарий блокирует адрес сервера теста")
        profile_route = settings["main_proxy"] if scenario is not None else route
        profile = profile_for_route(profile_route)
        profile_check = manual_check((profile["proxy"]["name"],)) if profile else nullcontext()
        tls_context = ssl.create_default_context()
        if measurement is not None:
            measurement.check()
        with profile_check, listener(route, scenario, node_dns=settings.get("whitelist_node_dns"), **kwargs) as port:
            for streams in (1, 4):
                group = {"streams": streams, "passes": []}
                results.append(group)
                for _ in range(2):
                    if measurement is not None:
                        measurement.check()
                    group["passes"].append(measure_pass(port, streams, tls_context, **kwargs))
        if measurement is not None:
            measurement.check()
        return {"route": route, "results": results}
    except Canceled:
        return {"route": route, "results": [group for group in results if group["passes"]], "canceled": True}
    finally:
        with RUN_LOCK:
            ACTIVE_RUN = None
        LOCK.release()
