"""Embedded scenario editor for a subscription profile."""

import json
from html import escape
from pathlib import Path
from urllib.parse import urlencode

from ui_i18n import asset, text
from vpn_profile_config import POOL


RETURN_URL = "/?tab=vpn&view=subscriptions"
RETURN_TABS = ("scenarios", "services", "dns", "routes")


def editor_url(channel, *, return_to_scenarios=False, return_tab=None, rule_index=None, revision=None):
    params = {"tab": "vpn", "profile_scenario": channel, "scenario_embed": 1}
    destination = return_tab or ("scenarios" if return_to_scenarios else None)
    if destination in RETURN_TABS:
        params["return_tab"] = destination
    if rule_index is not None and revision:
        params.update(profile_rule=rule_index, profile_revision=revision)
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


def _rule_row(position, match, scenario, route, *, count="—", enabled=True):
    from service_routes_panel import readonly_rule_state

    return (f'<tr><td><div class="rule-order"><span>{position}</span></div></td><td>{match}</td>'
            f'<td>{scenario}</td><td>{count}</td><td>{escape(route)}</td><td>—</td><td>—</td>'
            f'<td>{readonly_rule_state(enabled)}</td></tr>')


def primary_rules_table(channel, state, *, native_count, searching=False, applied=True, active_name=None, leaving=False):
    from service_routes_panel import scenario_fallback_row, service_rule_count

    url = escape(editor_url(channel, return_tab="services"), quote=True)
    name = escape(state["name"])
    link = (f'<a class="rule-name-link" href="{url}" title="{name}" data-scenario-editor'
            f' aria-haspopup="dialog">{name}</a>')
    if leaving:
        title = text("Действующий сценарий до применения черновика")
        status = f'<p class="profile-rule-leaving"><strong>{title}</strong> · {link}</p>'
        return status, ''

    status = ""
    if not applied:
        status += f'<p class="hint">{text("Правила профиля из черновика вступят в силу после применения.")}</p>'
    if active_name:
        status += f'<p class="hint">{text("Сейчас действует профиль")}: {escape(active_name)}</p>'

    rules = state["rules"]
    if searching:
        return status, ''

    targets = {row["id"]: target_label(row["id"], row["label"]) for row in state["targets"]}
    targets["DIRECT"] = "DIRECT (TRANSIT)"
    rows = []
    for position, rule in enumerate(rules, 1):
        rule_name = rule.get("name")
        rule_name = (rule_name.strip() if isinstance(rule_name, str) else "") or f'{text("Правило")} {position}'
        rule_url = escape(editor_url(channel, return_tab="services", rule_index=position - 1,
                                     revision=state.get("revision")), quote=True)
        rule_name = escape(rule_name)
        name_link = (f'<a class="rule-name-link" href="{rule_url}" title="{rule_name}"'
                     f' data-scenario-editor aria-haspopup="dialog">{rule_name}</a>')
        route = targets.get(rule["target"], rule["target"])
        count = service_rule_count(rule) if rule.get("conditions") else "—"
        rows.append(_rule_row(native_count + position, name_link, link, route, count=count, enabled=rule["enabled"]))
    fallback = state["fallback"]
    rows.append(scenario_fallback_row(len(rules) + native_count + 1, link, targets.get(fallback, fallback),
                                      capture=fallback != "DIRECT"))
    return status, '<tbody>' + ''.join(rows) + '</tbody>'


def render(channel, state, *, return_to_scenarios=False, return_tab=None):
    from dns_table_ui import group_dialog, group_editor_script, groups_table, table_styles
    from scenario_json_ui import render_tabs
    from scenario_panel import render_rules_table
    from vpn_provider_scenario import scenario_document

    title = text("Сценарий профиля подписки")
    head = ('<!doctype html><html lang="ru"><head><meta charset="utf-8">'
            '<meta name="viewport" content="width=device-width,initial-scale=1">'
            f'<title>{escape(title)}</title><style></style></head><body>')
    destination = return_tab or ("scenarios" if return_to_scenarios else None)
    return_params = {"tab": destination}
    if destination == "routes":
        return_params["route_view"] = "container"
    return_url = "/?" + urlencode(return_params) if destination in RETURN_TABS else RETURN_URL
    back = f'<a class="action-button" href="{escape(return_url, quote=True)}" data-scenario-dismiss>{text("Отмена")}</a>'
    if state is None:
        return (head + '<section class="panel"><div class="scenario-toolbar">'
                f'<h2>{escape(title)}</h2>{back}</div><p role="alert">{text("Профиль подписки не найден.")}</p>'
                '</section></body></html>')

    reset_attributes = '' if state["custom"] else ' disabled'
    heading = (
        '<section class="panel scenario-settings-panel"><div class="scenario-toolbar scenario-name-toolbar">'
        f'<input id="provider-scenario-name" name="name" aria-label="{text("Название сценария")}"'
        f' value="{escape(state["name"], quote=True)}" maxlength="100" required>'
        '<div class="scenario-actions">'
        f'<button type="button" data-provider-reset{reset_attributes}>{text("Вернуть правила провайдера")}</button>'
        + back + '<button type="submit">' + text("Сохранить в черновик") + '</button></div></div>'
        '<p role="status" data-provider-status></p></section>'
    )
    targets = [{**row, "label": target_label(row["id"], row["label"])} for row in state["targets"]]
    fallback = (f'<select id="provider-scenario-fallback" class="route-select" name="fallback"'
                f' aria-label="{text("Маршрут по умолчанию")}" required>'
                + _route_options(targets, state["fallback"]) + '</select>')
    add_rule = f'<button type="button" data-provider-add-rule aria-haspopup="dialog">{text("Создать правило")}</button>'
    rules = render_rules_table([], fallback, len(state["rules"]) + 1, add_rule, body_id="provider-rule-rows")
    checked_ipv6 = ' checked' if state["ipv6"] else ''
    checked_fakeip = ' checked' if state.get("fake_ip") else ''
    dns = (
        '<section class="panel" data-provider-dns-groups><div class="dns-table-toolbar">'
        f'<h2>{text("DNS-группы")}</h2><div class="scenario-actions">'
        f'<label class="dns-fake-toggle"><input type="checkbox" name="ipv6"{checked_ipv6}> IPv6</label>'
        f'<label class="dns-fake-toggle"><input type="checkbox" name="fake_ip"{checked_fakeip}> FakeIP</label>'
        '</div></div>'
        + groups_table(body_id="provider-dns-rows")
        + text('<div class="dns-actions"><button type="button" data-dns-group-add aria-haspopup="dialog">'
               'Добавить DNS-группу</button></div></section>')
    )
    if state["geodata"]:
        geo_contents = (text('<table class="provider-geodata-table"><thead><tr><th>Источник</th><th>Размер</th>'
                            '<th>Состояние</th><th>Ссылки</th></tr></thead><tbody>')
                        + _asset_rows(state["geodata"]) + '</tbody></table>')
    else:
        geo_contents = f'<p class="hint">{text("Профиль не использует GeoDAT.")}</p>'
    geodata = f'<section class="panel"><div class="scenario-toolbar"><h2>GeoDAT</h2></div>{geo_contents}</section>'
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
    fields = (
        f'<form id="provider-scenario-form" method="post" action="/api/configuration/stage"'
        f' data-provider-channel="{escape(channel, quote=True)}">'
        + heading + geodata + rules + dns + '</form>'
    )
    tabs = render_tabs("provider", fields, scenario_document(channel, state),
                       action="subscription_scenario_json_save", inputs={"channel": channel})
    return (
        head + tabs + rule_dialog
        + group_dialog("provider-dns-group-dialog") + table_styles() + group_editor_script()
        + f'<script type="application/json" id="provider-scenario-data">{payload}</script><script>{script}</script></body></html>'
    )
