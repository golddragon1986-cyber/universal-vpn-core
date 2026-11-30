"""Bounded HTTPS tests via an isolated loopback-only Mihomo listener."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import http.client
import json
import os
import re
import socket
import subprocess
import tempfile
import threading
import time

from dns_panel import receive, read_socks_address
from router_routes import ROOT

HOST = "speed.cloudflare.com"
SAMPLE_BYTES = 2 * 1024**2
LOCK = threading.Lock()


def scenario_config(settings, choices):
    from geodata_service_files import provider_file
    from quick_scenarios import service_rows
    from service_routes_panel import read_services

    preset = settings.get("quick_scenario")
    selected = settings["main_proxy"]
    if selected not in choices and selected != "DIRECT":
        raise ValueError("Основной маршрут теста отсутствует в активном ядре")
    if preset == "all":
        return {}, ["MATCH," + selected]
    if preset == "outside-ru":
        return {}, ["DOMAIN-SUFFIX,ru,DIRECT", "DOMAIN-SUFFIX,su,DIRECT", "MATCH," + selected]
    providers, rules = {}, []
    items = service_rows(read_services()) if settings["services_enabled"] else []
    for row in items:
        if not row.get("enabled", True) or row["target"] == "PASS":
            continue
        target = row["target"]
        if target == "SELECTOR":
            target = selected
        elif target == "BLOCK":
            target = "REJECT"
        elif target not in choices and target not in {"DIRECT", "REJECT"}:
            target = "CHANNEL-" + target
        for provider in row.get("geo_sets", []):
            path, behavior, fmt = provider_file(provider)
            providers[provider] = {"type": "file", "path": str(path), "behavior": behavior, "format": fmt}
            rules.append(f"RULE-SET,{provider},{target}" + (",no-resolve" if behavior == "ipcidr" else ""))
        for field, rule in (("domains", "DOMAIN-SUFFIX"), ("exact_domains", "DOMAIN"),
                            ("keyword_domains", "DOMAIN-KEYWORD"), ("regex_domains", "DOMAIN-REGEX"),
                            ("networks", "IP-CIDR")):
            for value in row.get(field, []):
                rules.append(f"{rule},{value},{target}" + (",no-resolve" if field == "networks" else ""))
    if preset not in {"blocked", "all", "outside-ru"}:
        template = (ROOT / "default_config_candidate.yaml").read_text(encoding="utf-8")
        for name in ("RU-BLOCKED", "RU-BLOCKED-LOCAL"):
            entry = re.search(r"(?ms)^  " + name + r":\n(.*?)(?=^  \S|^[a-z][a-z0-9-]*:|\Z)", template)
            if not entry:
                continue
            fields = dict(re.findall(r"(?m)^    (type|path|behavior|format):\s*([^\n]+)", entry[1]))
            if fields.get("type") == "file" and "path" in fields:
                providers[name] = fields
                rules.append(f"RULE-SET,{name},{selected}")
    fallback = selected if selected == "TRANSIT" or any(rule.endswith(",TRANSIT") or ",TRANSIT,no-resolve" in rule for rule in rules) else "DIRECT"
    rules.append("MATCH," + fallback)
    return providers, rules


@contextmanager
def listener(route, scenario=None):
    if route in {"DIRECT", "TRANSIT"}:
        yield None
        return
    text = (ROOT / "default_config_candidate.yaml").read_text(encoding="utf-8")
    with socket.socket() as port_probe:
        port_probe.bind(("127.0.0.1", 0))
        port = port_probe.getsockname()[1]
    sections = []
    for name in ("proxies", "proxy-providers", "proxy-groups"):
        section = re.search(r"(?ms)^" + name + r":.*?(?=^[a-z][a-z0-9-]*:|\Z)", text)
        if section:
            sections.append(section.group().rstrip())
    if not sections:
        raise ValueError("Конфигурация VPN недоступна")
    inbound = {"name": "quick-speed", "type": "socks", "listen": "127.0.0.1", "port": port}
    providers, rules = scenario or ({}, ["MATCH,REJECT"])
    if scenario is None:
        inbound["proxy"] = route
    config = ("log-level: error\nmode: rule\nprofile: {store-selected: false, store-fake-ip: false}\n"
              + "\n".join(sections) + "\nlisteners:\n  - " + json.dumps(inbound)
              + "\nrule-providers: " + json.dumps(providers) + "\nrules:\n"
              + "".join("  - " + json.dumps(rule) + "\n" for rule in rules))
    with tempfile.TemporaryDirectory(prefix=".wizard-speed-", dir=ROOT) as tmp:
        from pathlib import Path
        config_file = Path(tmp) / "config.yaml"
        config_file.write_text(config, encoding="utf-8")
        with tempfile.TemporaryFile() as log:
            process = subprocess.Popen(["mihomo", "-d", tmp, "-f", str(config_file)], stdout=log, stderr=log,
                                       env={**os.environ, "GOMEMLIMIT": "32MiB", "GOGC": "35", "SAFE_PATHS": str(ROOT)})
            try:
                deadline = time.monotonic() + 8
                while time.monotonic() < deadline:
                    if process.poll() is not None:
                        raise RuntimeError("Не удалось запустить изолированный тест VPN")
                    try:
                        with socket.create_connection(("127.0.0.1", port), timeout=.2):
                            break
                    except OSError:
                        time.sleep(.1)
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


def download(port):
    class ThroughSocks(http.client.HTTPSConnection):
        def connect(self):
            if port is None:
                return super().connect()
            with_socket = socket.create_connection(("127.0.0.1", port), timeout=self.timeout)
            try:
                with_socket.sendall(b"\x05\x01\x00")
                if receive(with_socket, 2) != b"\x05\x00":
                    raise OSError("SOCKS не принял соединение")
                hostname = HOST.encode("ascii")
                with_socket.sendall(b"\x05\x01\x00\x03" + bytes([len(hostname)]) + hostname + b"\x01\xbb")
                if receive(with_socket, 3) != b"\x05\x00\x00":
                    raise OSError("VPN не подключился к серверу теста")
                read_socks_address(with_socket)
                self.sock = self._context.wrap_socket(with_socket, server_hostname=HOST)
            except Exception:
                with_socket.close()
                raise

    conn = ThroughSocks(HOST, timeout=8)
    try:
        conn.request("GET", f"/__down?bytes={SAMPLE_BYTES}", headers={"Cache-Control": "no-store"})
        response = conn.getresponse()
        if response.status != 200:
            raise OSError(f"Сервер теста вернул HTTP {response.status}")
        remaining = SAMPLE_BYTES
        deadline = time.monotonic() + 20
        while remaining:
            if time.monotonic() >= deadline:
                raise TimeoutError("Истекло время загрузки")
            chunk = response.read(min(remaining, 64 * 1024))
            if not chunk:
                raise OSError("Сервер теста вернул неполный ответ")
            remaining -= len(chunk)
        return SAMPLE_BYTES
    finally:
        conn.close()


def measure_pass(port, streams):
    errors = []
    for attempt in range(2):
        if attempt:
            time.sleep(0.5)
        start = time.monotonic()
        try:
            with ThreadPoolExecutor(max_workers=streams) as pool:
                size = sum(pool.map(download, [port] * streams))
            return round(size * 8 / 1_000_000 / (time.monotonic() - start), 1)
        except (OSError, ValueError, http.client.HTTPException) as error:
            errors.append(str(error))
    return " / ".join(dict.fromkeys(errors))


def measure(requested):
    from configuration_draft import preview
    from routing_panel import global_info, read_settings

    if not LOCK.acquire(blocking=False):
        raise ValueError("Другой замер уже выполняется")
    try:
        choices = global_info().get("all", [])
        scenario = None
        with preview():
            if requested == "scenario":
                route = "scenario"
                scenario = scenario_config(read_settings(), choices)
            elif requested == "DIRECT" or requested.startswith("CHANNEL-") and requested in choices:
                route = requested
            else:
                raise ValueError("Недоступный маршрут замера")
        if scenario is None and route not in {"DIRECT", "TRANSIT", "REJECT"} and route not in choices:
            candidate = "CHANNEL-" + route
            if candidate not in choices:
                raise ValueError("Маршрут теста отсутствует в активном ядре")
            route = candidate
        if route == "REJECT":
            raise ValueError("Сценарий блокирует адрес сервера теста")
        results = []
        with listener(route, scenario) as port:
            for streams in (1, 4):
                mbps = []
                for _ in range(2):
                    mbps.append(measure_pass(port, streams))
                results.append({"streams": streams, "passes": mbps})
        return {"route": route, "results": results}
    finally:
        LOCK.release()
