"""Embedded scenario editor for a subscription profile."""

import json
from html import escape
from pathlib import Path
from urllib.parse import urlencode

from ui_i18n import asset, text
from vpn_profile_config import POOL


RETURN_URL = "/?tab=vpn&view=subscriptions"
RETURN_TABS = ("scenarios", "services", "dns")


def editor_url(channel, *, return_to_scenarios=False, return_tab=None):
    params = {"tab": "vpn", "profile_scenario": channel, "scenario_embed": 1}
    destination = return_tab or ("scenarios" if return_to_scenarios else None)
    if destination in RETURN_TABS:
        params["return_tab"] = destination
    return "/?" + urlencode(params)


def target_label(target, label):
    if target == POOL:
        return text(label) if label == "Пул профиля" else label
    if label.startswith("Недоступен: "):
        return text("Недоступен:") + " " + label.removeprefix("Недоступен: ")
    return label


def _route_options(targets, selected=None):
    return "".join(
        f'<option value="{escape(row["id"], quote=True)}"{" selected" if row["id"] == selected else ""}>'
        f'{escape(row["label"])}</option>' for row in targets
    )


def _asset_rows(assets):
    from vpn_subscriptions import format_bytes

    rows = []
    for asset_row in assets:
        links = []
        for field, label in (("url", "Источник"), ("mirror", "Зеркало")):
            url = asset_row.get(field)
            if isinstance(url, str) and url.startswith("https://"):
                links.append(f'<a href="{escape(url, quote=True)}" target="_blank" rel="noopener noreferrer">{text(label)}</a>')
        size = format_bytes(asset_row["size"]) if asset_row["size"] is not None else text("В кэше файла нет")
        status = text("Требуется для профиля" if asset_row["used"] else "Не требуется для профиля")
        rows.append(f'<tr><td>{escape(asset_row["name"])}</td><td>{escape(size)}</td>'
                    f'<td>{escape(status)}</td><td>{" · ".join(links)}</td></tr>')
    return "".join(rows)


def _rule_row(position, match, route, *, enabled=True, fallback=False):
    status = text("Включено" if enabled else "Отключено")
    state = "state-on" if enabled else "state-off"
    group = ' class="profile-rule-fallback"' if fallback else ''
    return (f'<tr{group}><td><div class="rule-order"><span>{position}</span></div></td><td>{match}</td>'
            f'<td>—</td><td>{escape(route)}</td><td>—</td>'
            f'<td><span class="profile-rule-status {state}">{status}</span></td><td></td></tr>')


def primary_rules_table(channel, state, *, native_count, searching=False, applied=True, active_name=None, leaving=False):
    from service_routes_panel import render_condition_summary

    url = escape(editor_url(channel, return_tab="services"), quote=True)
    link = (f'<a class="action-button" href="{url}" data-scenario-editor aria-haspopup="dialog">'
            f'{text("Открыть настройки профиля")}</a>')
    name = escape(state["name"])
    if leaving:
        title = text("Действующий сценарий до применения черновика")
        status = f'<p class="profile-rule-leaving"><strong>{title}</strong> · {name} {link}</p>'
        return status, '', '', 0

    description = text("Правила профиля идут после правил клиентов и перед правилами основной конфигурации.")
    status = f'<p class="hint">{description}</p>'
    if not applied:
        status += f'<p class="hint">{text("Правила профиля из черновика вступят в силу после применения.")}</p>'
    if active_name:
        status += f'<p class="hint">{text("Сейчас действует профиль")}: {escape(active_name)}</p>'

    rules = state["rules"]
    if searching:
        return status, '', '', len(rules)

    targets = {row["id"]: target_label(row["id"], row["label"]) for row in state["targets"]}
    targets["DIRECT"] = "DIRECT (TRANSIT)"
    title = text("Правила профиля подписки")
    rows = [f'<tr class="rule-section"><th colspan="7" scope="rowgroup"><div><span>{title} · {name}</span>'
            f'{link}</div></th></tr>']
    for position, rule in enumerate(rules, 1):
        match = (render_condition_summary(rule.get("conditions"))
                 or f'<code>{escape(rule["match"])}</code>')
        route = targets.get(rule["target"], rule["target"])
        rows.append(_rule_row(position, match, route, enabled=rule["enabled"]))
    fallback = state["fallback"]
    match = '<strong>' + text("Маршрут профиля, если правила не совпали") + '</strong>'
    last_row = _rule_row(len(rules) + native_count + 1, match, targets.get(fallback, fallback), fallback=True)
    return status, '<tbody>' + ''.join(rows) + '</tbody>', '<tbody>' + last_row + '</tbody>', len(rules)


def render(channel, state, *, return_to_scenarios=False, return_tab=None):
    title = text("Сценарий профиля подписки")
    head = ('<!doctype html><html lang="ru"><head><meta charset="utf-8">'
            '<meta name="viewport" content="width=device-width,initial-scale=1">'
            f'<title>{escape(title)}</title><style></style></head><body>')
    destination = return_tab or ("scenarios" if return_to_scenarios else None)
    return_url = "/?" + urlencode({"tab": destination}) if destination in RETURN_TABS else RETURN_URL
    back = f'<a class="action-button" href="{escape(return_url, quote=True)}" data-scenario-dismiss>{text("Отмена")}</a>'
    if state is None:
        return (head + '<section class="panel"><div class="scenario-toolbar">'
                f'<h2>{escape(title)}</h2>{back}</div><p role="alert">{text("Профиль подписки не найден.")}</p>'
                '</section></body></html>')

    heading = (
        f'<section class="panel"><div class="scenario-toolbar"><h2>{escape(title)}</h2>{back}</div>'
        f'<label for="provider-scenario-name">{text("Название сценария")}</label>'
        f'<input id="provider-scenario-name" name="name" value="{escape(state["name"], quote=True)}"'
        ' maxlength="100" required></section>'
    )
    targets = [{**row, "label": target_label(row["id"], row["label"])} for row in state["targets"]]
    rules = text(
        '<section class="panel"><div class="scenario-toolbar"><h2>Правила</h2>'
        '<button type="button" data-provider-add-rule>Создать правило</button></div>'
        '<table class="provider-rules-table"><thead><tr><th>Порядок</th><th>Правило</th>'
        '<th>Маршрут</th><th>Состояние</th><th>Действия</th></tr></thead><tbody data-provider-rules></tbody></table>'
        '<label for="provider-scenario-fallback">Маршрут по умолчанию</label>'
        '<select id="provider-scenario-fallback" name="fallback" required>'
    ) + _route_options(targets, state["fallback"]) + '</select></section>'
    dns = (
        text('<section class="panel"><div class="scenario-toolbar"><h2>DNS-серверы</h2><div class="scenario-actions">'
             '<label><input type="checkbox" name="ipv6"')
        + (' checked' if state["ipv6"] else '')
        + text('> IPv6</label><button type="button" data-provider-add-dns>Добавить DNS</button></div></div>'
               '<table class="provider-dns-table"><thead><tr><th>Порядок</th><th>Условие DNS</th><th>Адрес</th>'
               '<th>Состояние</th><th>Действия</th></tr></thead><tbody data-provider-dns></tbody></table>'
               '<p class="hint">Пустое условие использует DNS-сервер по умолчанию.</p></section>')
    )
    if state["geodata"]:
        geo_contents = (text('<table class="provider-geodata-table"><thead><tr><th>Источник</th><th>Размер</th>'
                            '<th>Состояние</th><th>Ссылки</th></tr></thead><tbody>')
                        + _asset_rows(state["geodata"]) + '</tbody></table>')
    else:
        geo_contents = f'<p class="hint">{text("Профиль не использует GeoDAT.")}</p>'
    geodata = f'<section class="panel"><div class="scenario-toolbar"><h2>GeoDAT</h2></div>{geo_contents}</section>'
    reset_attributes = '' if state["custom"] else ' disabled'
    footer = (text('<section class="panel provider-scenario-footer"><p role="status" data-provider-status></p>'
                   '<div class="scenario-actions"><button type="button" data-provider-reset')
              + reset_attributes + text('>Вернуть правила провайдера</button>'
                                        '<button type="submit">Сохранить</button></div></section>'))
    rule_dialog = (
        text('<dialog id="provider-rule-dialog" class="rule-editor-dialog" aria-labelledby="provider-rule-title">'
             '<form id="provider-rule-form"><h2 id="provider-rule-title">Редактировать правило</h2>'
             '<div data-provider-condition-editor></div>'
             '<p class="hint" data-provider-condition-error role="alert" hidden></p>'
             '<label for="provider-rule-target">Маршрут</label>'
             '<select id="provider-rule-target" name="target" required>')
        + _route_options(targets)
        + text('</select><div class="rule-editor-actions"><button type="button" data-provider-rule-cancel>Отмена</button>'
               '<button type="submit">Сохранить</button></div></form></dialog>')
    )
    payload = json.dumps({**state, "targets": targets}, ensure_ascii=False).replace("<", "\\u003c")
    script = "\n".join(asset(Path(__file__).with_name(name)) for name in (
        "service_condition_editor.js", "vpn_provider_scenario_editor.js",
    ))
    return (
        head + f'<form id="provider-scenario-form" method="post" action="/api/actions/queue" data-provider-channel="{escape(channel, quote=True)}">'
        + heading + geodata + rules + dns + footer + '</form>' + rule_dialog
        + f'<script type="application/json" id="provider-scenario-data">{payload}</script><script>{script}</script></body></html>'
    )
