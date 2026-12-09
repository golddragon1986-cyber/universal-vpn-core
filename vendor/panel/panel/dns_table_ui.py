"""DNS group tables and their shared modal editor."""

import html
import json
from pathlib import Path

from ui_i18n import asset, text as _ui


def settings_groups(values):
    from dns_groups import groups_from_servers

    if "groups" in values:
        return values["groups"]
    return groups_from_servers(values.get("servers", ()))


def groups_table(*, body_id):
    table_head = _ui(
        '<th>Порядок</th><th class="dns-name">Название</th><th class="dns-addresses">Адреса</th>'
        '<th class="dns-scenario">Сценарий</th><th class="dns-route">Маршрут</th>'
        '<th>FakeIP</th><th>Состояние</th><th>Действия</th>'
    )
    return ('<div class="dns-table-scroll"><table class="dns-servers-table"><thead><tr>'
            f'{table_head}</tr></thead><tbody id="{html.escape(body_id, quote=True)}" data-dns-group-rows>'
            '</tbody></table></div>')


def group_dialog(ident):
    title = ident + "-title"
    return (
        f'<dialog id="{ident}" class="rule-editor-dialog dns-group-editor" aria-labelledby="{title}"><form>'
        f'<h2 id="{title}">{_ui("Создать DNS-группу")}</h2>'
        + _ui(
            '<div class="dns-group-fields">'
            '<label>Название<input name="name" maxlength="100" required></label>'
            '<label>Режим<select name="mode"><option value="serial">Последовательно</option>'
            '<option value="parallel">Параллельно</option></select></label>'
            '<label>Адреса<textarea name="addresses" rows="4" required spellcheck="false"></textarea>'
            '<small>По одному адресу на строку.</small></label>'
            '<label>Зоны<textarea name="zones" rows="4" spellcheck="false"></textarea>'
            '<small>По одной зоне на строку. Пустое поле означает DNS по умолчанию.</small></label>'
            '<label>Маршрут<select name="route" required></select></label>'
            '<label>FakeIP<select name="fake_ip"><option value="">Наследовать</option>'
            '<option value="1">Включено</option><option value="0">Отключено</option></select></label>'
            '</div><div class="rule-editor-actions"><button type="button" data-dns-group-cancel>Отмена</button>'
            '<button type="submit">Сохранить</button></div></form></dialog>'
        )
    )


def group_editor_script():
    return "<script>" + asset(Path(__file__).with_name("dns_group_editor.js")) + "</script>"


def table_styles():
    return """
<style>
body .unified-main .dns-table-scroll{overflow:auto;margin:12px 0}
body .unified-main .dns-servers-table{width:100%;min-width:760px;table-layout:auto}
body .unified-main .dns-servers-table td,body .unified-main .dns-servers-table th{padding:8px;vertical-align:middle}
body .unified-main .dns-servers-table th{white-space:nowrap}
body .unified-main .dns-servers-table :is(.dns-name,.dns-scenario,.dns-route){min-width:110px}
body .unified-main .dns-servers-table .dns-addresses{min-width:100px}
body .unified-main .dns-servers-table td{overflow-wrap:anywhere}
body .unified-main .dns-order{display:flex;align-items:center;gap:4px;white-space:nowrap}
body .unified-main .dns-order button{padding:0;width:28px;height:36px;min-width:28px}
body .unified-main .dns-servers-table button{white-space:nowrap;margin:0}
body .unified-main .dns-servers-table button.rule-name-link{background:transparent;border:0;padding:0;min-height:0;
  white-space:normal;text-align:start}
body .unified-main .dns-servers-table button.rule-name-link:is(:hover,:focus-visible){text-decoration:underline}
body .unified-main .dns-servers-table a.rule-name-link{font-weight:600}
.dns-group-list{margin:0;padding:0;list-style:none}
.dns-group-fields{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:12px}
body .unified-main .dns-group-fields label{display:grid;align-content:start;gap:4px;min-width:0;margin:0}
body .unified-main .dns-group-fields :is(input,textarea,select){width:100%;min-width:0;box-sizing:border-box;margin:0}
body .unified-main .dns-group-editor .rule-editor-actions{margin-top:16px}
.dns-group-fields small{color:var(--ui-muted)}
@media(max-width:560px){.dns-group-fields{grid-template-columns:minmax(0,1fr)}}
body .unified-main .dns-actions{display:flex;gap:10px;align-items:center;flex-wrap:wrap}
body .unified-main .dns-actions button{margin:0;height:40px;white-space:nowrap}
body .unified-main .dns-table-toolbar{display:flex;align-items:center;gap:16px;flex-wrap:wrap;margin-bottom:12px}
body .unified-main .dns-table-toolbar h2{margin:0;margin-right:auto}
body .unified-main .dns-fake-toggle{display:flex;align-items:center;gap:8px;margin:0;white-space:nowrap}
body .unified-main details.dns-table-panel .dns-fake-toggle{margin-inline-start:auto}
body .unified-main .dns-fake-toggle input{width:18px;height:18px;margin:0}
body .unified-main #dns-dirty{font-size:12px;color:var(--ui-muted)}
</style>"""


def render_settings(values, choices, *, wizard=False, scenario=None, shared=False, scene_groups=(), scenario_name="",
                    collapsible=False):
    from vpn_balancers import route_labels

    groups = settings_groups(values)
    labels = dict(route_labels())
    labels.update({"SELECTOR": _ui("Основной маршрут"), "DIRECT": _ui("Напрямую (DIRECT)")})
    routes = {route: labels.get(route, route.removeprefix("CHANNEL-"))
              for route in dict.fromkeys([*choices, *(group["route"] for group in groups)])}
    scene_groups = [{**group, "display_route": group.get("display_route") or labels.get(group["route"], group["route"])}
                    for group in scene_groups]
    seed = json.dumps({"routes": routes, "groups": groups, "sceneGroups": scene_groups,
                       "ownScope": scenario_name}, ensure_ascii=False).replace("<", "\\u003c")
    checked = ' checked' if values.get("fake_ip") else ''
    attrs = ' data-dns-wizard' if wizard else ''
    attrs += f' data-dns-scenario="{html.escape(scenario, quote=True)}"' if scenario else ''
    action = 'scenario_dns_save' if scenario else 'dns_save'
    scope = f'<input type="hidden" name="scenario" value="{html.escape(scenario, quote=True)}">' if scenario else ''
    submit = _ui('<span data-dns-step-status role="status"></span>') if wizard else (
        _ui('<button type="submit" disabled>Сохранить</button>') if scenario else
        _ui('<button type="submit" hidden disabled>Применить</button>')
    )
    fake_label = _ui("FakeIP (общая настройка)") if shared else "FakeIP"
    cache_button = "" if scenario else _ui(
        '<button type="submit" form="dns-cache-form" formnovalidate>Очистить DNS Cache</button>'
    )
    cache_form = ('<form method="post" class="runtime-action" id="dns-cache-form">'
                  '<input type="hidden" name="action" value="dns_flush"></form>') if not scenario else ''
    title = _ui("DNS-группы")
    if collapsible:
        opened = ' open' if wizard else ''
        panel_start = f'<details class="panel panel-spoiler dns-table-panel"{opened}><summary>{title}</summary>'
        panel_end = '</details>'
        heading = ""
    else:
        panel_start = '<div class="panel dns-table-panel">'
        panel_end = '</div>'
        heading = f'<h2>{title}</h2>'
    return (
        table_styles() + panel_start
        + f'<form method="post" action="/action" id="dns-table-form"{attrs}>'
        f'<input type="hidden" name="action" value="{action}"><input type="hidden" name="groups" value="">{scope}'
        f'<div class="dns-table-toolbar">{heading}'
        f'<label class="dns-fake-toggle"><input type="checkbox" name="fake_ip" value="1"{checked}> '
        f'<span data-dns-fake-label>{fake_label}</span></label>'
        f'{submit}<span id="dns-dirty" role="status"></span></div>'
        + groups_table(body_id="dns-table-body")
        + _ui('<div class="dns-actions"><button type="button" data-dns-group-add aria-haspopup="dialog">Добавить DNS-группу</button>')
        + cache_button + '</div></form>' + cache_form
        + f'<script type="application/json" id="dns-table-data">{seed}</script>' + panel_end
        + group_dialog("dns-group-dialog") + group_editor_script()
        + _ui("""<script>(() => {
    const form = document.getElementById("dns-table-form");
    const data = JSON.parse(document.getElementById("dns-table-data").textContent);
    const wizard = form.hasAttribute("data-dns-wizard");
    const apply = wizard ? document.getElementById("quick-dns-next") : form.querySelector("button[type=submit]");
    const fake = form.elements.fake_ip;
    const editor = window.dnsGroupEditor.mount(form, {
        ...data, dialog: "dns-group-dialog", defaultRoute: "SELECTOR", onChange: dirty,
    });
    const {groups} = editor;
    const signature = () => JSON.stringify([fake.checked, groups]);
    let baseline = signature();

    function payload() {
        const values = new URLSearchParams({action: form.elements.action.value, groups: JSON.stringify(groups)});
        if (fake.checked) values.set("fake_ip", "1");
        return values;
    }

    function dirty() {
        const changed = signature() !== baseline;
        document.getElementById("dns-dirty").textContent = changed ? "Есть неприменённые изменения" : "";
        if (wizard) form.dispatchEvent(new CustomEvent("wizard-dns-changed", {bubbles: true, detail: {changed}}));
        else apply.disabled = !changed;
        if (!wizard && !form.dataset.dnsScenario) window.configurationDraft?.set("dns", payload());
    }

    fake.addEventListener("change", dirty);
    if (wizard) {
        const status = form.querySelector("[data-dns-step-status]");
        const fakeLabel = form.querySelector("[data-dns-fake-label]");
        async function refreshScenarioGroups() {
            if (form.inert || apply.disabled) return;
            apply.disabled = true;
            status.textContent = "Загружаем DNS-группы сценария…";
            try {
                const response = await fetch("/api/quick-setup/dns-groups", {
                    cache: "no-store", signal: AbortSignal.timeout(10000),
                });
                if (!response.ok) throw new Error();
                const {groups: current} = await response.json();
                editor.setSceneGroups(current);
                fakeLabel.textContent = current.length ? "FakeIP (общая настройка)" : "FakeIP";
                status.textContent = "";
            } catch {
                editor.setSceneGroups([]);
                fakeLabel.textContent = "FakeIP";
                const retry = document.createElement("button");
                retry.type = "button";
                retry.textContent = "Повторить";
                retry.addEventListener("click", refreshScenarioGroups);
                status.replaceChildren("Не удалось загрузить DNS-группы сценария.", " ", retry);
            } finally {
                apply.disabled = false;
            }
        }
        form.closest("#quick-dns").addEventListener("wizard-dns-open", refreshScenarioGroups);
    }

    form.addEventListener("submit", async event => {
        const snapshot = signature();
        if (!wizard) {
            if (snapshot === baseline) event.preventDefault();
            else form.elements.groups.value = JSON.stringify(groups);
            return;
        }
        event.preventDefault();
        if (apply.disabled) return;
        const status = form.querySelector("[data-dns-step-status]");
        apply.disabled = true;
        form.inert = true;
        try {
            if (snapshot !== baseline) {
                status.textContent = "Сохраняем DNS…";
                const response = await fetch("/api/configuration/stage", {method: "POST", body: payload()});
                const result = await response.json();
                if (!response.ok || !result.ok) throw new Error(result.message || "Не удалось сохранить DNS");
                baseline = snapshot;
                dirty();
            }
            status.textContent = "";
            form.dispatchEvent(new Event("wizard-dns-confirmed", {bubbles: true}));
        } catch (error) {
            status.textContent = error.message;
        } finally {
            form.inert = false;
            apply.disabled = false;
        }
    });
    if (form.dataset.dnsScenario) {
        const url = new URL(location.href);
        const groupId = url.searchParams.get("dns_group");
        if (groupId !== null) {
            url.searchParams.delete("dns_group");
            history.replaceState(history.state, "", url);
            editor.openGroup(groupId);
        }
    }
})();</script>""")
    )
