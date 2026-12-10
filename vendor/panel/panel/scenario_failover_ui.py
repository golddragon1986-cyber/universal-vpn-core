"""Forms for named groups that switch between two scenarios."""

from html import escape
from pathlib import Path
from urllib.parse import urlencode

from connection_template import MAX_TIMEOUT_SECONDS
from quick_failover import FAILOVER_NAME_LIMIT, group_task, new_group_document, task_options
from ui_i18n import asset, text


def render_editor(settings, items, pairs, task_id=None):
    from routing_panel import available_main_routes, global_info, main_route_choices
    from scenario_json_ui import render_tabs
    from scenario_panel import field, list_keys, owned_scenarios, scenario_name, selection

    task = group_task(task_id) if task_id else None
    if task_id and not task:
        return f'<p role="alert">{text("Автопереключение не найдено.")}</p>'

    document = {"task_id": task_id, **task} if task else new_group_document()
    values = task_options(task) if task else document
    title = text("Редактирование автопереключения" if task_id else "Новое автопереключение")
    task_link = ""
    if task_id:
        url = escape("/?" + urlencode({"tab": "scheduler", "edit": task_id}), quote=True)
        task_link = f'<a class="action-button" href="{url}" target="_blank" rel="noopener">{text("Редактировать в Планировщике")}</a>'
    toolbar = f'<div class="scenario-toolbar"><h2>{title}</h2>{task_link}</div>'

    def render(fields):
        return '<section class="panel">' + toolbar + render_tabs(
            "scenario-failover", fields, document, action="scenario_failover_json_save",
            inputs={"task_id": task_id or ""},
        ) + '</section>'

    if values is None:
        return render(f'<p class="hint">{text("Измените настройки автопереключения во вкладке JSON.")}</p>')

    try:
        vpn_routes = [route for route in available_main_routes(global_info())
                      if route == "LOADBALANCE" or route.startswith(("CHANNEL-", "BAL-"))]
        routes = list(main_route_choices(vpn_routes))
    except (OSError, RuntimeError, ValueError):
        routes = []
    route_names = dict(routes)

    active, selected = selection(settings)
    keys = list_keys(settings, items, active, selected)
    owned = owned_scenarios(pairs)
    scenarios = [(key, scenario_name(settings, key)) for key in keys if key not in owned]

    def select_field(name, label, choices, placeholder):
        value = values.get(name, "")
        options = [f'<option value="" disabled{"" if value else " selected"}>{text(placeholder)}</option>']
        options.extend(f'<option value="{escape(key, quote=True)}"{" selected" if key == value else ""}>'
                       f'{escape(title)}</option>' for key, title in choices)
        return f'<label>{text(label)}<select name="{name}" required>' + "".join(options) + '</select></label>'

    def scenario_field(name, label):
        if not task_id:
            return select_field(name, label, scenarios, "Выберите сценарий")
        key = values[name]
        title = scenario_name(settings, key)
        return (f'<div class="scenario-failover-copy"><span>{text(label)}</span><strong>{escape(title)}</strong>'
                + field(name, key) + '</div>')

    def route_field(name, label):
        route = values.get(name, "")
        choices = routes
        if route and route not in route_names:
            title = route.removeprefix("CHANNEL-") + " · " + text("Маршрут недоступен")
            choices = [*routes, (route, title)]
        return select_field(name, label, choices, "Выберите канал")

    def input_field(name, label, kind="text", attributes=""):
        value = escape(str(values.get(name, "")), quote=True)
        return f'<label>{text(label)}<input name="{name}" type="{kind}" value="{value}" required{attributes}></label>'

    checked = " checked" if values["enabled"] else ""
    revision = field("revision", values["revision"]) if task_id and "revision" in values else ""
    hint = ""
    if not values.get("owned"):
        hint = '<p class="hint">' + escape(text(
            "Чтобы запустить автопереключение, выберите на главной один из сценариев группы и примените конфигурацию.")) + '</p>'
    script = asset(Path(__file__).with_name("scenario_failover_editor.js"))
    fields = (
        '<form id="scenario-failover-form" method="post" action="/api/configuration/stage">'
        + field("action", "scenario_failover_save") + (field("task_id", task_id) if task_id else "") + revision
        + '<fieldset class="scenario-failover-fields">'
        + '<div class="scenario-failover-settings">'
        + input_field("name", "Название автопереключения", attributes=f' maxlength="{FAILOVER_NAME_LIMIT}"')
        + f'<label class="scenario-failover-enabled"><input type="checkbox" name="enabled" value="1"{checked}>'
        + f'{text("Включено")}</label>'
        + '</div><div class="scenario-failover-pair">'
        + scenario_field("primary_scenario", "Основной сценарий")
        + route_field("primary_route", "Основной маршрут")
        + scenario_field("reserve_scenario", "Резервный сценарий")
        + route_field("reserve_route", "Резервный канал")
        + '</div><div class="scenario-failover-addresses">'
        + input_field("address", "Внешний адрес", "url")
        + input_field("control_address", "Контрольный адрес через DIRECT", "url")
        + '</div><div class="scenario-failover-numbers">'
        + input_field("interval", "Интервал проверки, с", "number", ' min="1" step="1"')
        + input_field("timeout_seconds", "Таймаут попытки, с", "number",
                      f' min="1" max="{MAX_TIMEOUT_SECONDS}" step="1"')
        + input_field("retries", "Повторов после сбоя", "number", ' min="0" step="1"')
        + '</div></fieldset>' + hint
        + '<p data-failover-save-status role="status"></p><div class="scenario-actions">'
        + f'<button type="button" data-scenario-dismiss>{text("Отмена")}</button>'
        + f'<button type="submit">{text("Сохранить")}</button></div></form><script>{script}</script>'
    )
    return render(fields)
