"""Scenario picker shared by the dashboard and the scenarios page."""
import json
from html import escape

from ui_i18n import text


SCENARIOS = (
    ("all", "Всё через VPN"),
    ("blocked", "Всё что заблокировано через VPN"),
    ("outside-ru", "Всё кроме России через VPN"),
    ("whitelist", "Работа в Белые списки"),
    ("custom", "Ручная настройка"),
)


def render_picker():
    from configuration_draft import active_bytes
    from routing_panel import read_settings

    active = json.loads(active_bytes("routing-settings.json") or b"{}").get("quick_scenario") or "custom"
    selected = read_settings().get("quick_scenario") or "custom"
    options = []
    for value, label in SCENARIOS:
        attributes = (' selected' if value == selected else '') + (' class="current-route"' if value == active else '')
        options.append(f'<option value="{value}"{attributes}>{escape(text(label))}</option>')
    return (
        '<form method="post" action="/action" data-scenario-picker>'
        '<input type="hidden" name="action" value="quick_scenario">'
        f'<label for="scenario-choice">{text("Сценарий")}</label>'
        '<select class="route-select" id="scenario-choice" name="scenario">'
        '<button type="button"><selectedcontent></selectedcontent></button>'
        + ''.join(options) + '</select></form>'
    )


def render():
    help_text = text("Выбранный сценарий сохраняется в черновик. Для его включения нажмите «Применить конфигурацию».")
    return (
        '<!doctype html><html lang="ru"><head><meta charset="utf-8">'
        '<meta name="viewport" content="width=device-width,initial-scale=1">'
        '<title>Universal VPN Core</title><style></style></head>'
        '<body><section class="panel scenario-panel">' + render_picker()
        + f'<p>{escape(help_text)}</p></section></body></html>'
    )
