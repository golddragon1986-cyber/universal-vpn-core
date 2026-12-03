"""List and edit the existing presets in the common configuration draft."""
import json
from html import escape
from urllib.parse import urlencode

from quick_scenarios import (
    VPN_EXCEPTIONS, fallback_target, pending_exception_rules, profile, scenario_id, scenario_owner, service_rows, sources_for,
)
from ui_i18n import text


SCENARIOS = (
    ("all", "Всё через VPN"),
    ("blocked", "Всё что заблокировано через VPN"),
    ("outside-ru", "Всё кроме России через VPN"),
    ("whitelist", "Работа в Белые списки"),
    ("custom", "Ручная настройка"),
)


def selection(settings):
    from configuration_draft import active_bytes
    active = json.loads(active_bytes("routing-settings.json") or b"{}").get("quick_scenario") or "custom"
    return active, settings.get("quick_scenario") or "custom"


def scenario_name(settings, key):
    return profile(settings, key).get("name") or text(dict(SCENARIOS)[key])


def render_picker():
    from routing_panel import read_settings

    settings = read_settings()
    active, selected = selection(settings)
    options = []
    for value, _ in SCENARIOS:
        attributes = (' selected' if value == selected else '') + (' class="current-route"' if value == active else '')
        options.append(f'<option value="{value}"{attributes}>{escape(scenario_name(settings, value))}</option>')
    return (
        '<form method="post" action="/action" data-scenario-picker>'
        '<input type="hidden" name="action" value="quick_scenario">'
        f'<label for="scenario-choice">{text("Сценарий")}</label>'
        '<select class="route-select" id="scenario-choice" name="scenario">'
        '<button type="button"><selectedcontent></selectedcontent></button>'
        + ''.join(options) + '</select></form>'
    )


def field(name, value):
    return f'<input type="hidden" name="{name}" value="{escape(str(value))}">'


def save(action, data):
    from dns_panel import parse_settings
    from geodata_panel import entries
    from geodata_transport import validate
    from routing_panel import read_settings, write_settings
    from service_routes_panel import read_services

    key = scenario_id(data.get("scenario", [""])[0])
    settings = read_settings()
    profiles = settings.setdefault("scenario_profiles", {})
    values = profiles.setdefault(key, {})
    if action == "scenario_dns_save":
        values["dns"] = parse_settings(data)
    elif action == "scenario_dns_reset":
        values.pop("dns", None)
    else:
        name = data.get("name", [""])[0].strip()
        if not name or len(name) > 100:
            raise ValueError("Укажите название сценария до 100 символов.")
        if name == text(dict(SCENARIOS)[key]):
            values.pop("name", None)
        else:
            values["name"] = name
        fallback = data.get("fallback", [""])[0]
        if fallback:
            if fallback not in fallback_routes():
                raise ValueError("Недопустимая группа маршрутизации")
            values["fallback"] = fallback
        else:
            values.pop("fallback", None)
        default = data.get("download_route", [""])[0]
        sources = entries()
        ids = sources_for(key, sources, read_services())
        overrides = {sid: validate(route[0]) for name, route in data.items()
                     if name.startswith("download_source_") and route[0]
                     and (sid := name.removeprefix("download_source_")) in ids
                     and (sid == "catalog-index" or sources.get(sid, {}).get("url"))}
        if default or overrides:
            values["geodata"] = {"route": validate(default) if default else "", "sources": overrides}
        else:
            values.pop("geodata", None)
    if not values:
        profiles.pop(key, None)
    if not profiles:
        settings.pop("scenario_profiles", None)
    write_settings(settings)
    return "Настройки сценария сохранены в черновик."


def select(name, choices, current, *, label=None):
    attrs = f' aria-label="{escape(label)}"' if label else ""
    options = "".join(f'<option value="{escape(value)}"{" selected" if value == current else ""}>'
                      f'{escape(title)}</option>' for value, title in choices)
    return f'<select name="{escape(name)}"{attrs}>{options}</select>'


def fallback_routes():
    from routing_panel import available_main_routes, global_info

    return list(dict.fromkeys(["SELECTOR", "DIRECT", "TRANSIT", "REJECT", *available_main_routes(global_info())]))


def render_list(settings, items, sources, label):
    active, selected = selection(settings)
    rows = []
    for key, _ in SCENARIOS:
        name = escape(scenario_name(settings, key))
        status = text("Действующий") if key == active else ""
        if key == selected and key != active:
            status = text("Выбран в черновике")
        status_class = ' class="scenario-active"' if key == active else ""
        own = sum(scenario_owner(row) == key for row in service_rows(items, settings, scenario=key))
        own += len(pending_exception_rules(key, items))
        geodata = sources_for(key, sources, items)
        edit = f'<a class="action-button" href="/?tab=scenarios&amp;edit={key}">{text("Изменить")}</a>'
        activate = ""
        if key != selected:
            activate = ('<form method="post" action="/action" data-scenario-picker>'
                        + field("action", "quick_scenario") + field("scenario", key)
                        + f'<button type="submit">{text("Выбрать")}</button></form>')
        rows.append(f'<tr><td{status_class}>{name}</td><td>{escape(status)}</td>'
                    f'<td>{escape(label(fallback_target(settings, key)))}</td>'
                    f'<td>{own}</td><td>{len(geodata)}</td><td><div class="scenario-actions">{edit}{activate}</div></td></tr>')
    return (text('<div class="panel scenario-list"><table><thead><tr><th>Сценарий</th><th>Статус</th>'
                 '<th>Маршрут по умолчанию</th><th>Собственные правила</th><th>GeoDAT</th><th>Действия</th></tr></thead><tbody>')
            + ''.join(rows) + '</tbody></table></div>')


def render_rules(key, settings, items, label, fallback):
    from service_routes_panel import service_edit_url, service_rule_count

    rows = []
    scoped = service_rows(items, settings, scenario=key)
    shared = sum(scenario_owner(row) is None for row in scoped)
    for position, row in enumerate(scoped):
        id_ = row.get("id") or "name:" + row["name"]
        owned = scenario_owner(row) == key
        url = service_edit_url(row)
        actions = ''
        if owned:
            url = url.replace("#service-editor", "&owner_scenario=" + key + "#service-editor")
            common = field("service_id", id_) + field("owner_scenario", key)
            for name, arrow, boundary in (("up", "↑", position == shared), ("down", "↓", position + 1 == len(scoped))):
                disabled = " disabled" if boundary else ""
                direction = text("Переместить выше" if name == "up" else "Переместить ниже")
                actions += ('<form method="post">' + common + field("action", "service_move") + field("direction", name)
                            + f'<button type="submit" aria-label="{escape(direction)}"{disabled}>{arrow}</button></form>')
            toggle = text("Отключить" if row.get("enabled", True) else "Включить")
            actions += ('<form method="post">' + common + field("action", "service_toggle")
                        + f'<button type="submit">{toggle}</button></form>')
            if row.get("scenario_custom"):
                actions += ('<form method="post">' + common + field("action", "service_delete")
                            + f'<button type="submit" class="danger">{text("Удалить")}</button></form>')
        state = text("Включено" if row.get("enabled", True) else "Отключено")
        rows.append(f'<tr><td>{position+1}</td><td><a href="{escape(url)}">{escape(row["name"])}</a></td>'
                    f'<td>{text("Сценарий" if owned else "Общее правило")}</td><td>{service_rule_count(row)}</td>'
                    f'<td>{escape(label(row.get("target", "SELECTOR")))}</td><td>{state}</td>'
                    f'<td><div class="scenario-actions">{actions}</div></td></tr>')
    pending = pending_exception_rules(key, items)
    for position, (name, target) in enumerate(pending, start=len(scoped) + 1):
        rows.append(f'<tr><td>{position}</td><td>{escape(name)}</td><td>{text("Сценарий")}</td><td>—</td>'
                    f'<td>{escape(label(target))}</td><td>{text("Подготовится при выборе сценария")}</td><td></td></tr>')
    url = escape("/?" + urlencode({"tab": "services", "owner_scenario": key}) + "#service-editor")
    return ('<div id="scenario-rule-results" class="panel">'
            + f'<div class="scenario-toolbar"><h2>{text("Правила")}</h2><a class="action-button" href="{url}">{text("Создать правило")}</a></div>'
            + text('<table><thead><tr><th>Порядок</th><th>Правило</th><th>Источник</th><th>Записей</th><th>Маршрут</th><th>Состояние</th><th>Действия</th></tr></thead><tbody>')
            + ''.join(rows)
            + f'<tr><td>{len(rows)+1}</td><td colspan="3">{text("Маршрут по умолчанию")}</td><td colspan="3">{fallback}</td></tr>'
            + '</tbody></table></div>')


def render_editor(key, settings, items, sources, label):
    from dns_panel import read_settings as read_dns, route_choices
    from dns_table_ui import render_settings
    from geodata_catalog import INDEX, index_route
    from geodata_panel import ROOT, TOKEN
    from geodata_transport import routes
    values = profile(settings, key)
    fallback = select("fallback", [("", text("По сценарию") + " · " + label(fallback_target(
        {**settings, "scenario_profiles": {}}, key)))] + [(route, label(route)) for route in fallback_routes()],
        values.get("fallback", ""), label=text("Маршрут по умолчанию"))
    fallback = fallback.replace("<select ", '<select form="scenario-settings-form" ', 1)
    rules = render_rules(key, settings, items, label, fallback)
    geodata = values.get("geodata", {})
    available = [(route, label(route)) for route in dict.fromkeys(["DIRECT", "SELECTOR", *routes()])]
    inherited = [("", text("По сценарию") if key in VPN_EXCEPTIONS else text("По настройкам источника"))]
    source_rows = []
    download_forms = []
    for sid in sorted(sources_for(key, sources, items), key=lambda sid: sources.get(sid, {}).get("name", sid).casefold()):
        item = sources.get(sid)
        if sid == "catalog-index":
            item = {"name": text("Поисковый индекс MetaCubeX"), "route": index_route(), "url": True,
                    "file": INDEX.name if INDEX.is_file() else None}
        if not item:
            continue
        ready = bool(item.get("file")) and (sid == "catalog-index" or (ROOT / item["file"]).is_file())
        action = ""
        if item.get("url"):
            option = select("download_source_" + sid, [("", text("Унаследовать"))] + available,
                            geodata.get("sources", {}).get(sid, ""), label=item["name"])
            form_id = "scenario-download-" + escape(sid)
            download_forms.append(f'<form method="post" id="{form_id}">'
                                  + field("action", "geodata_source_download") + field("operation", "refresh")
                                  + field("token", TOKEN) + field("id", sid) + field("scenario", key) + "</form>")
            action = f'<button type="submit" form="{form_id}">{text("Обновить" if ready else "Скачать")}</button>'
        else:
            option = text("Локальный файл")
        source_rows.append(f'<tr><td>{escape(item["name"])}</td><td>{option}</td><td>{action}</td></tr>')
    settings_form = (
        '<form method="post" id="scenario-settings-form" class="panel">'
        + field("action", "scenario_save") + field("scenario", key)
        + f'<div class="scenario-toolbar"><label>{text("Название сценария")} <input name="name" required maxlength="100" value="{escape(scenario_name(settings, key))}"></label>'
        + f'<button type="submit">{text("Сохранить")}</button></div>'
        + f'<h2>GeoDAT</h2><label>{text("Маршрут скачивания и обновления")} '
        + select("download_route", inherited + available, geodata.get("route", ""))
        + '</label>'
        + '<div id="scenario-geodata-sources">'
        + ('<table><tbody>' + ''.join(source_rows) + '</tbody></table>' if source_rows else
           f'<p class="hint">{text("У сценария пока нет источников GeoDAT.")}</p>')
        + '</div></form><div id="scenario-geodata-downloads">' + ''.join(download_forms) + '</div>')
    dns = values.get("dns")
    reset = ('<form method="post">' + field("action", "scenario_dns_reset") + field("scenario", key)
             + f'<button type="submit">{text("Использовать общие DNS")}</button></form>') if dns else ""
    inherited_dns = read_dns(shared=True)
    if not dns and key in {"outside-ru", "whitelist"}:
        inherited_dns = {**inherited_dns, "fake_ip": True}
    if not dns and key == "whitelist":
        inherited_dns["servers"] = [
            {"id": "whitelist-" + host, "name": label, "address": f"https://{host}/dns-query", "route": "SELECTOR", "enabled": True}
            for host, label in (("1.1.1.1", "Cloudflare"), ("8.8.8.8", "Google"))
        ]
    return (f'<a class="reset-button" href="/?tab=scenarios">{text("К списку сценариев")}</a>'
            + settings_form + rules + render_settings(dns or inherited_dns, route_choices(), scenario=key)
            + reset)


def render(params=None):
    from geodata_panel import entries
    from routing_panel import read_settings
    from service_routes_panel import ROUTE_LABELS, read_services
    from vpn_balancers import route_labels

    settings, items, sources = read_settings(), read_services(), entries()
    labels = route_labels()
    def label(route):
        return labels.get(route, text(ROUTE_LABELS.get(route, route.removeprefix("CHANNEL-"))))

    edit = (params or {}).get("edit", [""])[0]
    content = (render_editor(edit, settings, items, sources, label) if edit in dict(SCENARIOS)
               else render_list(settings, items, sources, label))
    help_text = text("Выбранный сценарий сохраняется в черновик. Для его включения нажмите «Применить конфигурацию».")
    return (
        '<!doctype html><html lang="ru"><head><meta charset="utf-8">'
        '<meta name="viewport" content="width=device-width,initial-scale=1">'
        '<title>Universal VPN Core</title><style></style></head>'
        '<body>' + content + f'<p class="hint">{escape(help_text)}</p></body></html>'
    )
