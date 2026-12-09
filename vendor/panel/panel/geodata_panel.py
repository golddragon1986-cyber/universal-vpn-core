from ui_i18n import text as _ui
"""Import and manage standalone Mihomo rule sets."""

import hashlib
import html
import json
import io
import os
import secrets
import socket
import ssl
import subprocess
import tempfile
import threading
import time
from contextlib import contextmanager, ExitStack, nullcontext
from datetime import datetime, timezone
from email import policy
from email.parser import BytesParser
from pathlib import Path
from urllib.parse import parse_qs, urljoin, urlsplit

from durable_io import sync_dir, write
from geodata_transport import connection_for, routes, validate
from vpn_subscriptions import fetch_subscription_response, subscription_target
from storage_space import require


ROOT = Path("/etc/mihomo/rules/geodata")
DEFAULT_SOURCES = Path("/usr/local/lib/mihomo-panel/default-state/geodata/sources.json")
TOKEN = secrets.token_urlsafe(32)
LOCK = threading.Lock()
MAX_FILE = 2 * 1024 * 1024
MAX_UPLOAD = 160 * 1024 * 1024
BEHAVIORS = {"domain": "Домены", "ipcidr": "IP-сети"}


def entries():
    index = ROOT / "sources.json"
    return json.loads(index.read_text(encoding="utf-8")) if index.exists() else {}


def source_rule_usage():
    from configuration_draft import ROOT as CONFIG_ROOT, active_bytes, preview, state_path
    from service_routes_panel import geo_sources

    active = CONFIG_ROOT / "rules/service-routes.json"
    with preview():
        versions = [active_bytes(active.name)]
        draft = state_path(active)
        if draft != active:
            versions.append(draft.read_bytes())

    result = {}
    for data in versions:
        for rule in json.loads(data or b"[]"):
            for source in geo_sources(rule):
                result.setdefault(source["id"], rule["name"])
    return result


def source_in_use_message(rule):
    return (_ui("GeoDAT используется в правиле") + f' «{rule}». '
            + _ui("Сначала уберите источник из правила."))


def scenario_source_ids(items):
    from quick_scenarios import EXCEPTION_SOURCES

    try:
        shipped = json.loads(DEFAULT_SOURCES.read_bytes())
    except (OSError, ValueError):
        shipped = {}
    if not isinstance(shipped, dict):
        shipped = {}
    preset_urls = {url for sources in EXCEPTION_SOURCES.values() for _, url, _, _ in sources}
    # Older installs seeded Telegram as a local file with a different ID.
    return {
        sid for sid, item in items.items()
        if item.get("scenario_created") or sid in shipped or item.get("url") in preset_urls
        or (item.get("name") == "telegram-ip" and item.get("behavior") == "ipcidr" and not item.get("url"))
    }


def save_entries(items):
    ROOT.mkdir(mode=0o700, exist_ok=True)
    write(ROOT / "sources.json", json.dumps(items, ensure_ascii=False).encode())


def timestamp():
    return datetime.now(timezone.utc).strftime("%Y-%m-%d %H:%M UTC")


def source_url(value):
    url = value.strip()
    try:
        target = urlsplit(url)
        if (target.scheme != "https" or not target.hostname or target.username is not None
                or target.port == 0 or target.fragment or len(url) > 4096
                or any(ord(char) <= 32 or ord(char) == 127 for char in url)):
            raise ValueError
    except ValueError:
        raise ValueError("Укажите корректную HTTPS-ссылку на источник GeoDAT.") from None
    return url


def parse_source_mirrors(value, primary_url=""):
    if isinstance(value, str):
        value = value.splitlines()
    if not isinstance(value, (list, tuple)) or any(not isinstance(url, str) for url in value):
        raise ValueError("Укажите корректные HTTPS-ссылки на зеркала GeoDAT.")
    mirrors = dict.fromkeys(source_url(url) for url in value if url.strip())
    mirrors.pop(primary_url, None)
    return list(mirrors)


def source_urls(source):
    primary = source.get("url")
    return [primary, *source.get("mirrors", ())] if primary else []


def update_source_mirrors(sid, mirrors):
    with LOCK:
        items = entries()
        source = items.get(sid)
        if not source or not source.get("url"):
            raise ValueError("У источника нет адреса для обновления.")
        urls = parse_source_mirrors(mirrors, source["url"])
        if urls == source.get("mirrors", []):
            return
        if urls:
            source["mirrors"] = urls
        else:
            source.pop("mirrors", None)
        save_entries(items)


def register_source(name, url, route="DIRECT", *, reuse=False, scenario_created=False, mirrors=()):
    name = name.strip()
    if not 1 <= len(name) <= 100:
        raise ValueError("Укажите название источника.")
    url = source_url(url)
    mirrors = parse_source_mirrors(mirrors, url)
    route = validate(route)
    with LOCK:
        items = entries()
        if reuse:
            for sid, row in items.items():
                if row.get("url") == url:
                    return sid
        sid = secrets.token_hex(16)
        items[sid] = {"name": name, "kind": "mrs" if is_mrs_url(url) else "geodat", "url": url,
                      "route": route, "updated": timestamp()}
        if mirrors:
            items[sid]["mirrors"] = mirrors
        if scenario_created:
            items[sid]["scenario_created"] = True
        save_entries(items)
        return sid


def download(url, progress=None, *, connect=socket.create_connection):
    context = ssl.create_default_context()
    for _ in range(6):
        try:
            target, port, addresses = subscription_target(url)
            status, location, data, *_subscription_metadata = fetch_subscription_response(
                target, port, addresses, {"User-Agent": "UvpnC/GeoDAT"}, context, progress=progress, connect=connect)
        except ValueError:
            raise ValueError("Не удалось загрузить файл по публичному HTTPS-адресу.") from None
        if status == 200:
            return data
        if status not in (301, 302, 303, 307, 308) or not location:
            raise ValueError(f"Источник вернул HTTP {status}.")
        url = urljoin(url, location)
    raise ValueError("Слишком много перенаправлений.")


def is_mrs_url(url):
    return urlsplit(url).path.lower().endswith(".mrs")


def read_form(content_type, data):
    if content_type.startswith("application/x-www-form-urlencoded"):
        return {name: values[0] for name, values in parse_qs(data.decode("utf-8")).items()}
    if not content_type.startswith("multipart/form-data;"):
        raise ValueError("Неверный формат загрузки.")
    message = BytesParser(policy=policy.default).parsebytes(
        b"Content-Type: " + content_type.encode("ascii") + b"\r\n\r\n" + data)
    if not message.is_multipart() or message.defects:
        raise ValueError("Файл не получен полностью.")
    result = {}
    for part in message.iter_parts():
        name = part.get_param("name", header="content-disposition")
        if name not in {"operation", "token", "name", "file"} or name in result or part.is_multipart():
            raise ValueError("Неверные поля загрузки.")
        raw = part.get_payload(decode=True)
        result[name] = raw if name == "file" else raw.decode("utf-8")
    return result


def detect_behavior(data):
    from geodata_service_files import mrs_command

    if not data or len(data) > MAX_FILE:
        raise ValueError("Выберите непустой файл .mrs размером до 2 МиБ.")
    if data[:4] != b"\x28\xb5\x2f\xfd":
        raise ValueError("Файл имеет неверный формат .mrs.")
    require(ROOT,len(data),'Проверка MRS')
    with tempfile.TemporaryDirectory(prefix=".check-", dir=ROOT) as tmp:
        candidate = Path(tmp) / "source.mrs"
        candidate.write_bytes(data)
        for behavior in BEHAVIORS:
            try:
                result = subprocess.run(
                    mrs_command(98304, behavior, "mrs", str(candidate), "/dev/null"),
                    env={**os.environ, "GOGC": "35", "GOMEMLIMIT": "80MiB"},
                    capture_output=True, timeout=15)
            except subprocess.TimeoutExpired:
                raise ValueError("Mihomo не успел проверить файл.") from None
            if result.returncode == 0:
                return behavior
    raise ValueError("Mihomo не прочитал файл .mrs.")


@contextmanager
def read_request(content_type, stream, length):
    """Spool large DAT uploads to disk rather than keeping the database in RAM."""
    if not 0 < length <= MAX_UPLOAD + 16384:raise ValueError('Размер файла должен быть не больше 160 МиБ.')
    if content_type.startswith('application/x-www-form-urlencoded'):
        if length>16384:raise ValueError('Слишком большой запрос GeoDAT.')
        body=stream.read(length)
        if len(body)!=length:raise ValueError('Данные получены не полностью.')
        yield read_form(content_type,body);return
    header=BytesParser(policy=policy.default).parsebytes(b'Content-Type: '+content_type.encode('ascii')+b'\r\n\r\n')
    boundary=header.get_boundary()
    if header.get_content_type()!='multipart/form-data' or not boundary or len(boundary)>70 or any(ord(c)<32 or ord(c)>126 for c in boundary):
        raise ValueError('Неверный формат загрузки.')
    require(ROOT,length*2,'Загрузка файла и подготовка копии')
    marker=b'\r\n--'+boundary.encode('ascii');buffer=b'';remaining=length
    def fill():
        nonlocal buffer,remaining
        data=stream.read(min(65536,remaining)) if remaining else b''
        if not data:raise ValueError('Файл не получен полностью.')
        remaining-=len(data);buffer+=data
    def take(size):
        nonlocal buffer
        while len(buffer)<size:fill()
        result,buffer=buffer[:size],buffer[size:];return result
    def until(delimiter,sink,limit):
        nonlocal buffer
        total=0
        while True:
            index=buffer.find(delimiter)
            count=index if index>=0 else max(0,len(buffer)-len(delimiter)+1)
            total+=count
            if total>limit:raise ValueError('Превышен допустимый размер данных загрузки.')
            if not isinstance(sink,io.BytesIO):require(ROOT,count,'Загрузка файла')
            sink.write(buffer[:count]);buffer=buffer[count:]
            if index>=0:buffer=buffer[len(delimiter):];return
            fill()
    with ExitStack() as stack:
        if take(len(marker))!=marker[2:]+b'\r\n':raise ValueError('Неверная граница загрузки.')
        result={}
        while True:
            raw=io.BytesIO();until(b'\r\n\r\n',raw,8192)
            part=BytesParser(policy=policy.default).parsebytes(raw.getvalue()+b'\r\n\r\n')
            name=part.get_param('name',header='content-disposition')
            if name not in {'operation','token','name','file'} or name in result or part.is_multipart():raise ValueError('Неверные поля загрузки.')
            if name=='file':
                ROOT.mkdir(mode=0o700,exist_ok=True)
                sink=stack.enter_context(tempfile.TemporaryFile(dir=ROOT))
            else:sink=io.BytesIO()
            until(marker,sink,MAX_UPLOAD if name=='file' else 4096)
            if name=='file':sink.seek(0);result[name]=sink
            else:result[name]=sink.getvalue().decode('utf-8')
            ending=take(2)
            if ending==b'--':
                if len(buffer)+remaining>2:raise ValueError('Неверное завершение загрузки.')
                tail=buffer+(stream.read(remaining) if remaining else b'')
                if tail not in (b'',b'\r\n'):raise ValueError('Неверное завершение загрузки.')
                break
            if ending!=b'\r\n':raise ValueError('Неверная граница загрузки.')
        yield result


def upload_dat(items, sid, name, source):
    from geodata_search import LimitedStream, detect_database
    source.seek(0,2);size=source.tell();source.seek(0)
    if not 0<size<=MAX_UPLOAD:raise ValueError('Выберите непустой файл .dat размером до 160 МиБ.')
    require(ROOT,size,'Сохранение GeoDAT')
    behavior=detect_database(LimitedStream(source,MAX_UPLOAD+1,time.monotonic()+180))
    source.seek(0);digest=hashlib.sha256()
    fd,temporary=tempfile.mkstemp(prefix='.upload-',dir=ROOT)
    try:
        with os.fdopen(fd,'wb') as out:
            while chunk:=source.read(65536):
                require(ROOT,len(chunk),'Сохранение GeoDAT');digest.update(chunk);out.write(chunk)
            out.flush();os.fsync(out.fileno())
        filename=f'{sid}-{digest.hexdigest()}.dat'
        os.replace(temporary,ROOT/filename);sync_dir(ROOT)
        items[sid]={'name':name,'kind':'geodat','behavior':behavior,'url':'','file':filename,'size':size,'updated':timestamp()}
        try:save_entries(items)
        except OSError:
            if entries().get(sid,{}).get('file')!=filename:(ROOT/filename).unlink(missing_ok=True)
            raise
    finally:
        if os.path.exists(temporary):os.unlink(temporary)
    return 'Локальная база GeoDAT добавлена.'


def handle(form, progress=None, *, expected_behavior=None, vpn_route=None, node_dns=None, scenario=None):
    from configuration_draft import LOCK as CONFIG_LOCK
    from geodata_search import with_source_urls

    if not secrets.compare_digest(form.get("token", ""), TOKEN):
        raise ValueError("Обновите вкладку GeoDAT и повторите действие.")
    operation = form.get("operation")
    if form.get("id") == "catalog-index":
        from geodata_catalog import manage_index
        from quick_scenarios import download_route
        override = download_route("catalog-index", entries(), scenario) if operation == "refresh" else None
        return manage_index(operation, form.get("route", "DIRECT"), download_via=override)
    if operation == "register":
        register_source(form.get("name", ""), form.get("url", ""), form.get("route", "DIRECT"),
                        scenario_created=bool(scenario), mirrors=form.get("mirrors", ""))
        return "Ссылка на источник GeoDAT сохранена."
    if operation == "set_mirrors":
        update_source_mirrors(form.get("id"), form.get("mirrors", ""))
        return "Зеркала источника GeoDAT сохранены."
    removing = operation in {"remove", "delete_file"}
    with (CONFIG_LOCK if removing else nullcontext()), LOCK:
        items = entries()
        sid = form.get("id")
        old = items.get(sid)
        if (removing or operation == "set_route") and sid in scenario_source_ids(items):
            raise ValueError(_ui("Источник GeoDAT управляется сценарием."))
        if removing and old is not None:
            if rule := source_rule_usage().get(sid):
                raise ValueError(source_in_use_message(rule))
        if operation == "set_route":
            if not old or not old.get("url"):
                raise ValueError("У источника нет адреса для обновления.")
            old["route"] = validate(form.get("route", "DIRECT"))
            save_entries(items)
            return "Маршрут загрузки GeoDAT сохранён."
        if operation == "remove":
            if old is None:
                raise ValueError("Источник уже удалён.")
            del items[sid]
            save_entries(items)
            if old.get("file"):
                (ROOT / old["file"]).unlink(missing_ok=True)
                sync_dir(ROOT)
            return "Источник удалён."
        if old and operation == "delete_file" and old.get("url"):
            previous = old.get("file")
            old.pop("file", None)
            old.pop("size", None)
            save_entries(items)
            if previous:
                (ROOT / previous).unlink(missing_ok=True)
                sync_dir(ROOT)
            return "Локальный файл удалён. Ссылка сохранена."
        stored_route = old.get("route", "DIRECT") if old else "DIRECT"
        from quick_scenarios import download_route
        route = vpn_route or (download_route(sid, items, scenario) if operation == "refresh" else None) or stored_route
        if (old and old.get("url") and old.get("kind") == "geodat" and operation == "refresh"
                and (expected_behavior is not None or not is_mrs_url(old["url"]))):
            previous = old.get("file")
            from geodata_search import save_database
            filename = sid + "-" + secrets.token_hex(8) + ".dat"
            def report_download(received):
                if progress is not None:
                    progress("Загружено " + format(received / 1048576, ".1f") + " МиБ")
            with connection_for(route, vpn_required=vpn_route is not None, node_dns=node_dns) as connect:
                kind, size = with_source_urls(old, lambda url: save_database(
                    url, ROOT / filename, progress=report_download, connect=connect,
                    expected_behavior=expected_behavior or old.get("behavior")))
            old.update(file=filename, size=size, behavior=kind, updated=timestamp())
            try:
                save_entries(items)
            except OSError:
                if entries().get(sid, {}).get("file") != filename:
                    (ROOT / filename).unlink(missing_ok=True)
                raise
            if previous:
                (ROOT / previous).unlink(missing_ok=True)
                sync_dir(ROOT)
            return "Локальная база GeoDAT обновлена." if previous else "Локальная база GeoDAT скачана."
        if operation == "refresh":
            if not old or not old.get("url"):
                raise ValueError("У источника нет адреса для обновления.")
            if expected_behavior is not None:
                raise ValueError("Источник должен содержать доменную базу GeoSite.")
            name, url = old["name"], old["url"]
        elif operation == "upload":
            name = form.get("name", "").strip()
            url = ""
            if not 1 <= len(name) <= 100:
                raise ValueError("Укажите название набора.")
            sid = secrets.token_hex(16)
        else:
            raise ValueError("Неизвестное действие GeoDAT.")
        def report_download(received):
            progress("Загружено " + format(received / 1048576, ".1f") + " МиБ")

        def check_mrs(data):
            digest = hashlib.sha256(data).hexdigest()
            filename = f"{sid}-{digest}.mrs"
            if old and old.get("file") == filename and (ROOT / filename).is_file():
                return data, filename, None
            behavior = detect_behavior(data)
            if old and old.get("behavior") not in (None, behavior):
                raise ValueError("Источник вернул набор другого типа. Добавьте его как новый источник.")
            return data, filename, behavior

        ROOT.mkdir(mode=0o700, exist_ok=True)
        if url:
            require(ROOT, MAX_FILE, 'Обновление MRS')
            with connection_for(route, vpn_required=vpn_route is not None, node_dns=node_dns) as connect:
                data, filename, behavior = with_source_urls(old, lambda candidate: check_mrs(
                    download(candidate, report_download if progress else None, connect=connect)))
        else:
            data = form.get("file", b"")
            source=io.BytesIO(data) if isinstance(data,bytes) else data
            magic=source.read(4);source.seek(0)
            if magic!=b'\x28\xb5\x2f\xfd':return upload_dat(items,sid,name,source)
            data, filename, behavior = check_mrs(source.read(MAX_FILE+1))
        if behavior is None:
            return "Источник уже актуален."
        require(ROOT,len(data),'Сохранение MRS')
        write(ROOT / filename, data)
        items[sid] = {**(old or {}), "name": name, "kind": "mrs", "behavior": behavior, "url": url, "file": filename,
                      "size": len(data), "updated": timestamp(), "route": stored_route}
        try:
            save_entries(items)
        except OSError:
            if entries().get(sid, {}).get("file") != filename:
                (ROOT / filename).unlink(missing_ok=True)
            raise
        if old and old.get("file") and old["file"] != filename:
            (ROOT / old["file"]).unlink(missing_ok=True)
            sync_dir(ROOT)
        return "Источник обновлён." if old else "Источник добавлен."


def index_source():
    from geodata_catalog import INDEX, INDEX_URL, index_route

    try:
        stat = INDEX.stat()
    except FileNotFoundError:
        stat = None
    return {
        "kind": "catalog", "name": _ui("Поисковый индекс MetaCubeX"),
        "url": INDEX_URL, "route": index_route(),
        "file": INDEX.name if stat else "", "size": stat.st_size if stat else 0,
        "updated": datetime.fromtimestamp(stat.st_mtime, timezone.utc).strftime("%Y-%m-%d %H:%M UTC") if stat else "—",
    }


def source_table(rows):
    return (_ui('<table class="geodata-sources-table"><thead><tr><th>Название</th><th>Тип</th><th>Размер</th>'
                '<th>Добавлен / обновлён</th><th>Маршрут загрузки</th><th>Управление</th></tr></thead><tbody>')
            + "".join(rows) + '</tbody></table>')


def source_row(item, route, actions, *, kind=None, name_link=None, mirror_editor=None):
    escape = html.escape
    name = escape(item["name"])
    urls = source_urls(item)
    url = "&#10;".join(escape(value) for value in (urls or [_ui("Локальный файл")]))
    type_label = "index" if item.get("kind") == "catalog" else {"domain": "Domain", "ipcidr": "IP"}.get(item.get("behavior"), "—")
    size = f"{item['size'] / 1024:.1f}" + _ui(" КиБ") if item.get("file") and item.get("size") is not None else "—"
    if name_link:
        title = f'<a class="rule-name-link" href="{escape(name_link)}" data-scenario-source-edit>{name}</a>'
    elif mirror_editor is not None and urls:
        mirrors = "&#10;".join(escape(value) for value in urls[1:])
        title = (f'<a class="geodata-source-edit" href="#geodata-mirror-editor" aria-haspopup="dialog" '
                 f'data-geodata-mirror="{escape(mirror_editor)}" data-primary="{escape(urls[0])}" '
                 f'data-mirrors="{mirrors}">{name}</a>')
    else:
        title = f'<strong>{name}</strong>'
    return (f'<tr><td title="{name}&#10;{url}">{title}</td>'
            f'<td title="{escape(kind or type_label)}">{type_label}</td><td data-geodata-size>{size}</td>'
            f'<td class="geodata-timestamp">{escape(item.get("updated") or "—")}</td><td>{route}</td>'
            f'<td class="geodata-actions">{actions}</td></tr>')


def render(message=""):
    escape = html.escape
    token = f'<input type="hidden" name="token" value="{TOKEN}">'
    from vpn_balancers import route_labels

    choices = {"DIRECT": _ui("Напрямую (DIRECT)"), "SELECTOR": _ui("Основной маршрут")}
    try:
        balancers = route_labels()
        choices.update((route, balancers.get(route, route.removeprefix("CHANNEL-"))) for route in routes())
    except (OSError, ValueError, RuntimeError):
        pass

    def route_select(selected, name="", *, save=False):
        options = dict(choices)
        if selected not in options:
            options[selected] = _ui("Недоступно") + " · " + selected
        items = "".join(
            f'<option value="{escape(route)}"{" selected" if route == selected else ""}>{escape(label)}</option>'
            for route, label in options.items()
        )
        label = _ui("Маршрут загрузки") + (" · " + name if name else "")
        submit = ' onchange="this.form.requestSubmit()"' if save else ""
        return f'<select name="route" aria-label="{escape(label)}"{submit}>{items}</select>'

    fields = _ui('<input name="name" aria-label="Название" placeholder="Название" maxlength="100" required>')
    file_field = (_ui('<span class="geodata-file"><input type="file" name="file" aria-label="Выберите файл .mrs или .dat" accept=".mrs,.dat" required><span class="geodata-file-button" aria-hidden="true">Выберите .mrs / .dat</span><span class="geodata-file-name" aria-live="polite"></span></span>'))
    mirror_field = _ui('<label class="geodata-mirror-field"><span>Резервные ссылки</span>'
                       '<textarea name="mirrors" rows="3" placeholder="По одной HTTPS-ссылке на строку"></textarea></label>')
    forms = []
    for op, title, submit, field, encoding in (
        ("upload", _ui('Загрузить файл'), _ui('Загрузить файл'), file_field, ' enctype="multipart/form-data"'),
        ("register", _ui('Источник GeoDAT'), _ui('Добавить источник'), _ui('<input type="url" name="url" aria-label="Ссылка" placeholder="Ссылка" maxlength="4096" required>'), ""),
    ):
        register = op == "register"
        form_class = "geodata-form geodata-register" if register else "geodata-form"
        forms.append(f'<details class="panel-spoiler"><summary>{title}</summary>'
                     f'<form class="{form_class}" method="post" action="/api/geodata"{encoding}>{token}'
                     f'<input type="hidden" name="operation" value="{op}">{fields}{field}'
                     + (route_select("DIRECT") + mirror_field if register else "") +
                     f'<button type="submit">{submit}</button></form></details>')
    from configuration_draft import applied
    from geodata_catalog import INDEX_DISABLED
    from quick_scenarios import runtime_scenario, scenario_owner, source_route, sources_for
    from routing_panel import read_settings
    from scenario_panel import editor_link, scenario_name
    from service_routes_panel import geo_sources, read_services

    rows = []
    index_disabled = INDEX_DISABLED.exists()
    used = source_rule_usage()
    sources = entries()
    managed_ids = scenario_source_ids(sources)
    with applied():
        settings = read_settings()
        try:
            service_rows = read_services()
        except FileNotFoundError:
            service_rows = []
        active_scenario = runtime_scenario(settings)
    active_ids = sources_for(active_scenario, sources, service_rows, settings) if active_scenario else set()
    shared_ids = {ref["id"] for rule in service_rows if scenario_owner(rule) is None for ref in geo_sources(rule)}
    scenario_link = editor_link(active_scenario, scenario_name(settings, active_scenario)) if active_ids else ""
    for sid, item in [("catalog-index", index_source()), *sources.items()]:
        managed = sid in managed_ids
        if managed and sid != "catalog-index" and sid not in active_ids and sid not in shared_ids:
            continue
        url = item.get("url") or ""
        geodat = item.get("kind") == "geodat" and not is_mrs_url(url)
        behavior = item.get("behavior")
        suffix = {"domain": ":domain", "ipcidr": ":ip"}.get(behavior, "")
        kind = ("GeoDAT" if geodat else "MRS") + suffix
        if sid == "catalog-index":
            kind = _ui("Индекс · отключён" if index_disabled else "Индекс · включён")
        def button(operation, label, attrs="", *, blocked=None):
            queued = operation == "refresh"
            action = "/action" if queued else "/api/geodata"
            queue_field = '<input type="hidden" name="action" value="geodata_source_download">' if queued else ""
            slot = "download" if queued and not item.get("file") and not managed else operation
            button_class = ' class="danger"' if operation in ("delete_file", "remove") else ""
            title = f' title="{escape(blocked)}"' if blocked else ""
            disabled = " disabled" if blocked else ""
            return (f'<form class="geodata-action-{slot}" method="post" action="{action}" {attrs}{title}>{token}{queue_field}'
                    f'<input type="hidden" name="id" value="{escape(sid)}">'
                    f'<input type="hidden" name="operation" value="{operation}">'
                    f'<button type="submit"{button_class}{disabled}>{label}</button></form>')
        blocked = source_in_use_message(used[sid]) if sid in used else None
        refresh_label = _ui('Скачать') if not item.get("file") else _ui('Обновить')
        actions = (f'<button class="geodata-refresh-placeholder" type="button" disabled>{_ui("Обновить")}</button>'
                   if url and not item.get("file") and not managed else "")
        if url:
            actions += button("refresh", refresh_label)
        if not managed and item.get("file") and url:
            actions += button("delete_file", _ui('Удалить файл'),
                              _ui('onsubmit="return confirm(\'Удалить локальную копию базы?\')" '), blocked=blocked)
        if sid == "catalog-index":
            actions += button("enable" if index_disabled else "disable", _ui("Включить" if index_disabled else "Отключить"))
        elif managed:
            if sid in active_ids:
                actions += f'<span class="geodata-scenario-link">{scenario_link}</span>'
        else:
            actions += button("remove", _ui('Удалить'),
                              _ui('onsubmit="return confirm(\'Удалить этот источник?\')" '), blocked=blocked)
        route_form = "—"
        if url and managed:
            selected = item.get("route", "DIRECT")
            if sid in active_ids:
                selected = source_route(sid, sources, settings, active_scenario) or selected
            label = choices.get(selected, _ui("Недоступно") + " · " + selected)
            route_form = f'<span title="{escape(label)}">{escape(label)}</span>'
        elif url:
            route_form = (f'<form class="geodata-route-form" method="post" action="/api/geodata">{token}'
                          f'<input type="hidden" name="operation" value="set_route">'
                          f'<input type="hidden" name="id" value="{escape(sid)}">'
                          f'{route_select(item.get("route", "DIRECT"), item["name"], save=True)}</form>')
        rows.append(source_row(item, route_form, f'<div class="geodata-action-grid">{actions}</div>' if actions else "—",
                               kind=kind, mirror_editor=sid if url and sid != "catalog-index" else None))
    status = f'<p class="msg" role="status">{escape(message)}</p>' if message else ""
    listing = source_table(rows)
    mirror_dialog = (
        '<dialog id="geodata-mirror-editor" class="rule-editor-dialog" aria-labelledby="geodata-mirror-title">'
        f'<form method="post" action="/api/geodata">{token}'
        '<input type="hidden" name="operation" value="set_mirrors"><input type="hidden" name="id">'
        + _ui('<h2 id="geodata-mirror-title">Изменить зеркала GeoDAT <span data-geodata-edit-name></span></h2>'
              '<label class="geodata-mirror-field"><span>Ссылка</span><input type="url" name="primary" readonly></label>')
        + mirror_field + _ui('<footer class="rule-editor-actions">'
                             '<button type="button" data-geodata-mirror-cancel>Отмена</button>'
                             '<button type="submit">Сохранить</button></footer></form></dialog>'))
    return ('<!doctype html><html lang="ru"><head><meta charset="utf-8"><title>GeoDAT</title></head><body>'
            + status + "".join('<div class="panel">' + form + '</div>' for form in forms)
            + _ui('<div class="panel"><h2>Источники GeoDAT</h2>') + listing + '</div>' + mirror_dialog +
            '<style>.geodata-form{display:grid;grid-template-columns:minmax(0,220px) minmax(0,360px) max-content;'
            'gap:10px;align-items:center;margin-top:12px}'
            '.geodata-form:has(select){grid-template-columns:minmax(0,190px) minmax(0,1fr) minmax(0,180px) max-content}'
            'body .unified-main .geodata-form>input:not([type=hidden]){width:100%;min-width:0;margin:0;height:40px}'
            'body .unified-main .geodata-form>button{margin:0;height:40px;justify-self:start}'
            '.geodata-register>button{grid-area:1 / 4}'
            '.geodata-mirror-field{grid-column:1 / -1;display:grid;gap:6px;min-width:0}'
            'body .unified-main .geodata-mirror-field :is(textarea,input){width:100%;min-width:0;margin:0}'
            '#geodata-mirror-editor form{display:grid;gap:14px}'
            '#geodata-mirror-title{margin:0;overflow-wrap:anywhere}'
            'body .unified-main .geodata-source-edit{color:inherit;font-weight:650;text-underline-offset:3px}'
            '.geodata-form>input:focus::placeholder{color:transparent}'
            '.geodata-file{position:relative;display:flex;align-items:center;gap:10px;min-width:0;height:40px}'
            'body .unified-main .geodata-file>input{position:absolute;inset:0;width:100%;height:100%;margin:0;opacity:0;cursor:pointer}'
            '.geodata-file-button{display:inline-flex;align-items:center;flex:none;height:40px;box-sizing:border-box;'
            'padding:0 12px;border:1px solid var(--ui-border);border-radius:8px;background:var(--ui-button);font-size:14px;font-weight:600}'
            '.geodata-file:hover .geodata-file-button{background:var(--ui-button-hover)}'
            '.geodata-file:focus-within .geodata-file-button{outline:2px solid var(--ui-primary);outline-offset:2px}'
            '.geodata-file-name{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;color:var(--ui-muted)}'
            'body .unified-main .geodata-sources-table{width:100%;min-width:940px;table-layout:fixed}'
            'body .unified-main .geodata-sources-table :is(th,td){box-sizing:border-box;padding:10px 6px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}'
            'body .unified-main .geodata-sources-table th:nth-child(2){width:66px}'
            'body .unified-main .geodata-sources-table th:nth-child(3){width:82px}'
            'body .unified-main .geodata-sources-table th:nth-child(4){width:152px}'
            'body .unified-main .geodata-sources-table .geodata-timestamp{font-size:13px;font-variant-numeric:tabular-nums;white-space:normal;text-overflow:clip}'
            'body .unified-main .geodata-sources-table th:nth-child(5){width:166px}'
            'body .unified-main .geodata-sources-table th:last-child{width:264px}'
            'body .unified-main .geodata-route-form{margin:0}'
            'body .unified-main :is(.geodata-form,.geodata-route-form) select{width:100%;min-width:0;margin:0}'
            'body .unified-main .geodata-action-grid{display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1.3fr) minmax(0,1fr);gap:3px;align-items:center}'
            'body .unified-main .geodata-action-grid form{display:block;margin:0;min-width:0}'
            'body .unified-main .geodata-action-grid :is(.geodata-action-download,.geodata-action-delete_file){grid-column:2}'
            'body .unified-main .geodata-action-grid :is(.geodata-action-enable,.geodata-action-disable,.geodata-action-remove){grid-column:3}'
            'body .unified-main .geodata-scenario-link{grid-column:2 / -1;padding-inline-start:6px;'
            'white-space:normal;overflow-wrap:anywhere}'
            'body .unified-main .geodata-scenario-link:only-child{grid-column:1 / -1;padding-inline-start:0}'
            'body .unified-main .geodata-action-grid button{box-sizing:border-box;width:100%;height:40px;margin:0;padding:8px 4px;'
            'font-size:13px;white-space:nowrap;text-align:center}'
            'body .unified-main .geodata-action-enable button{background:#16803c;border-color:#16803c;color:#fff;font-weight:700}'
            'body .unified-main .geodata-action-disable button{background:#c62828;border-color:#c62828;color:#fff;font-weight:700}'
            '@media(max-width:700px){.geodata-form,.geodata-form:has(select){grid-template-columns:minmax(0,1fr)}'
            '.geodata-register>button{grid-area:auto}}</style>'
            '<script>document.querySelectorAll(".geodata-file").forEach(field=>{'
            'const input=field.querySelector("input"),name=field.querySelector(".geodata-file-name");'
            'const update=()=>{name.textContent=input.files[0]?.name||"";name.title=name.textContent;};'
            'input.addEventListener("change",update);update();});'
            'const mirrors=document.getElementById("geodata-mirror-editor");'
            'const mirrorForm=mirrors.querySelector("form");'
            'const sourceName=mirrors.querySelector("[data-geodata-edit-name]");'
            'document.querySelectorAll("[data-geodata-mirror]").forEach(link=>link.addEventListener("click",event=>{'
            'event.preventDefault();'
            'sourceName.textContent="· "+link.textContent;'
            'mirrorForm.elements.namedItem("id").value=link.dataset.geodataMirror;'
            'mirrorForm.elements.primary.value=link.dataset.primary;'
            'mirrorForm.elements.mirrors.value=link.dataset.mirrors;mirrors.showModal();}));'
            'mirrors.querySelector("[data-geodata-mirror-cancel]").addEventListener("click",()=>mirrors.close());'
            '</script>'
            '</body></html>')
