"""List, create, and edit scenarios in the common configuration draft."""
from copy import deepcopy
import json
import secrets
import uuid
from html import escape
from urllib.parse import urlencode

from provider_priority import SCENARIO_PREFIX
from quick_failover import FAILOVER_CHOICE_PREFIX, configured_scenario_pairs
from quick_scenarios import (
    FALLBACK_ROUTES, USER_SCENARIO, VPN_EXCEPTIONS, default_fallback, fallback_target, pending_exception_rules, profile,
    scenario_id, scenario_kind, scenario_owner, scenario_sources,
    service_rows, source_key, source_override, source_route, sources_for,
)
from ui_i18n import text


SCENARIOS = (
    ("all", "Всё через VPN"),
    ("blocked", "Всё что заблокировано через VPN"),
    ("outside-ru", "Всё кроме России через VPN"),
    ("whitelist", "Работа в Белые списки"),
    ("custom", "Ручная настройка"),
)
SCENARIO_CREATED = "Сценарий создан в черновике."


def selection(settings, db=None, *, include_profile=False):
    from configuration_draft import active_bytes
    active = json.loads(active_bytes("routing-settings.json") or b"{}")
    if include_profile:
        from provider_priority import primary_scenario
        return primary_scenario(active, db), primary_scenario(settings, db)
    return active.get("quick_scenario") or "custom", settings.get("quick_scenario") or "custom"


def scenario_name(settings, key):
    if name := profile(settings, key).get("name"):
        return name
    if match := USER_SCENARIO.fullmatch(key):
        return new_scenario_name(int(match[1]))
    return text(dict(SCENARIOS)[key])


def new_scenario_name(index):
    return text("Новый сценарий") + (f" {index}" if index > 1 else "")


def editor_link(key, name, *, service_id=None, button=False):
    params = {"tab": "scenarios", "edit": key}
    if service_id is not None:
        params["service_id"] = service_id
    url = escape("/?" + urlencode(params))
    style = "action-button" if button else "rule-name-link"
    return f'<a class="{style}" href="{url}" data-scenario-editor aria-haspopup="dialog">{escape(name)}</a>'


def user_scenarios(settings):
    return sorted(((int(match[1]), key) for key in settings.get("scenario_profiles", {})
                   if (match := USER_SCENARIO.fullmatch(key))))


def list_keys(settings, items, active, selected):
    legacy = ("custom" in (active, selected, settings.get("quick_scenario") or "custom") or bool(profile(settings, "custom"))
              or any(scenario_owner(row) == "custom" for row in items))
    return [key for key, _ in SCENARIOS if key != "custom" or legacy] + [key for _, key in user_scenarios(settings)]


def owned_scenarios(pairs):
    return {key for pair in pairs if pair.owned for key in (pair.primary, pair.reserve)}


def render_scenario_options(choices, pairs=(), *, active=None, selected=None, group_as_option=False):
    labels = dict(choices)

    def option(key, group=None, *, members=(), disabled=False):
        name = labels[key]
        keys = members or (key,)
        attributes = (' selected' if selected in keys else '') + (' class="current-route"' if active in keys else '')
        if disabled:
            attributes += ' disabled'
        if group:
            attributes += f' data-scenario-name="{escape(name, quote=True)}"'
            role = text("Основной" if key == group.primary else "Резервный")
            name = f"{name} · {role}"
        return f'<option value="{escape(key, quote=True)}"{attributes}>{escape(name)}</option>'

    groups = [pair for pair in pairs if pair.owned and pair.primary in labels and pair.reserve in labels]
    grouped = owned_scenarios(groups)
    options = [option(key) for key in labels if key not in grouped]
    for group in groups:
        if group_as_option:
            key = FAILOVER_CHOICE_PREFIX + group.task_id
            labels[key] = group.name if group.enabled else f'{group.name} · {text("Отключено")}'
            options.append(option(key, members=(group.primary, group.reserve), disabled=not group.enabled))
        else:
            options.append(f'<optgroup label="{escape(group.name, quote=True)}">'
                           + option(group.primary, group) + option(group.reserve, group) + '</optgroup>')
    return "".join(options)


def subscription_scenario_options(db, main_route, *, active=None, selected=None):
    from provider_priority import channel_route, scenario_id as profile_scenario_id
    from vpn_provider_scenario import scenario_name as provider_name

    options = []
    for node in db.get("nodes", ()):
        if not node.get("provider_profile"):
            continue
        key = profile_scenario_id(node)
        route = channel_route(node)
        attributes = ' selected' if key == selected else ''
        if route != main_route:
            attributes += ' hidden disabled'
        if key == active:
            attributes += ' class="current-route"'
        options.append(f'<option value="{escape(key, quote=True)}" data-profile-route="{escape(route, quote=True)}"'
                       f'{attributes}>{escape(provider_name(node))}</option>')
    return ''.join(options)


def render_picker():
    from proxy_manager import read as read_proxies
    from routing_panel import read_settings
    from service_routes_panel import read_services

    settings = read_settings()
    db = read_proxies()
    active, selected = selection(settings, db, include_profile=True)
    keys = list_keys(settings, read_services(), active, selected)
    pairs = configured_scenario_pairs()
    options = render_scenario_options(((key, scenario_name(settings, key)) for key in keys),
                                      pairs, active=active, selected=selected, group_as_option=True)
    ordinary = settings.get("quick_scenario") or "custom"
    ordinary_choice = next((FAILOVER_CHOICE_PREFIX + pair.task_id for pair in pairs
                            if pair.owned and pair.primary in keys and pair.reserve in keys
                            and ordinary in (pair.primary, pair.reserve)), ordinary)
    options += subscription_scenario_options(db, settings["main_proxy"], active=active, selected=selected)
    return (
        '<form method="post" action="/action" data-scenario-picker>'
        '<input type="hidden" name="action" value="quick_scenario">'
        f'<label for="scenario-choice">{text("Сценарий")}</label>'
        f'<select class="route-select" id="scenario-choice" name="scenario"'
        f' data-normal-scenario="{escape(ordinary_choice, quote=True)}">'
        '<button type="button"><selectedcontent></selectedcontent></button>'
        + options + '</select></form>'
    )


def field(name, value):
    return f'<input type="hidden" name="{name}" value="{escape(str(value))}">'


def scenario_delete_button(key, name, *, failover=None):
    kind = f' data-scenario-delete-failover="{failover}"' if failover else ''
    return (f'<button type="button" class="danger" data-scenario-delete-open="{escape(key)}"'
            f' data-scenario-delete-name="{escape(name)}"{kind} aria-haspopup="dialog">{text("Удалить")}</button>')


def scenario_delete_dialog():
    scenario_title = escape(text("Удалить этот сценарий и его правила?"))
    failover_title = escape(text("Удалить автопереключение?"))
    owned = escape(text("Будут удалены задача планировщика, сценарии группы и их правила."))
    linked = escape(text("Будет удалена задача планировщика."))
    return (
        '<dialog id="scenario-delete-dialog" class="rule-editor-dialog" aria-labelledby="scenario-delete-heading"'
        ' aria-describedby="scenario-delete-name scenario-delete-details">'
        f'<h2 id="scenario-delete-heading" data-scenario-title="{scenario_title}" data-failover-title="{failover_title}">'
        f'{scenario_title}</h2>'
        '<p id="scenario-delete-name"></p>'
        f'<p id="scenario-delete-details" data-owned="{owned}" data-linked="{linked}" hidden></p>'
        '<form method="post" id="scenario-delete-form">'
        + field("action", "scenario_delete") + field("scenario", "") + field("confirm_scenario", "")
        + '<p data-import-status role="alert"></p><div class="rule-editor-actions">'
        + f'<button type="button" data-scenario-delete-cancel autofocus>{text("Отмена")}</button>'
        + f'<button type="submit" class="danger">{text("Удалить")}</button></div></form></dialog>'
    )


def save(action, data, report=lambda _stage: None):
    from routing_panel import read_settings, write_settings

    if action.startswith("scenario_geodata_"):
        return save_source(action, data)

    settings = read_settings()
    if action in {"scenario_create", "scenario_clone"}:
        return create_scenario(action, data, settings)
    key = scenario_id(data.get("scenario", [""])[0], settings)
    if action == "scenario_json_save":
        from scenario_manual_json import save as save_json

        return save_json(key, data.get("scenario_json", [""])[0], settings, report=report)
    if action == "scenario_delete":
        if data.get("confirm_scenario") != [key]:
            raise ValueError("Подтвердите удаление сценария.")
        return delete_scenario(key, settings)
    profiles = settings.setdefault("scenario_profiles", {})
    values = profiles.setdefault(key, {})
    if action == "scenario_dns_save":
        from dns_panel import parse_settings, persistable
        values["dns"] = persistable(parse_settings(data))
    elif action == "scenario_dns_reset":
        values.pop("dns", None)
    else:
        name = data.get("name", [""])[0].strip()
        if (not name and not USER_SCENARIO.fullmatch(key)) or len(name) > 100:
            raise ValueError("Укажите название сценария до 100 символов.")
        if not name or (key in dict(SCENARIOS) and name == text(dict(SCENARIOS)[key])):
            values.pop("name", None)
        else:
            values["name"] = name
        fallback = data.get("fallback", [""])[0]
        baseline = default_fallback(settings, key)
        if fallback == baseline and values.get("fallback") != fallback:
            fallback = ""
        if fallback:
            if fallback not in fallback_routes():
                raise ValueError("Недопустимая группа маршрутизации")
            values["fallback"] = fallback
        else:
            values.pop("fallback", None)
    if not values:
        profiles.pop(key, None)
    if not profiles:
        settings.pop("scenario_profiles", None)
    write_settings(settings)
    return "Настройки сценария сохранены в черновик."


def delete_scenario(key, settings):
    from scheduler import SCHEDULER

    if not USER_SCENARIO.fullmatch(key):
        raise ValueError("Базовый сценарий удалить нельзя.")
    if tasks := SCHEDULER.active_scenario_tasks(key):
        names = "\n".join(f"• «{' '.join(name.splitlines())}»" for name in tasks)
        raise ValueError("Сценарий используют задачи планировщика.\n" + names)
    if key in selection(settings):
        raise ValueError("Сначала выберите другой сценарий и примените конфигурацию.")
    if key in owned_scenarios(configured_scenario_pairs()):
        raise ValueError("Эта копия входит в автопереключение. Удалите группу целиком.")
    remove_scenarios(settings, (key,))
    return "Сценарий удалён."


def remove_scenarios(settings, keys):
    """Remove validated user scenarios and their private rules in the current draft."""
    from geodata_service_files import remove_providers
    from routing_panel import write_settings
    from service_routes_panel import read_services, write_services

    identifiers = {key: USER_SCENARIO.fullmatch(key) for key in keys}
    if not identifiers or not all(identifiers.values()):
        raise ValueError("Базовый сценарий удалить нельзя.")
    profiles = settings.get("scenario_profiles", {})
    for key in identifiers:
        profiles.pop(key, None)
    if not profiles:
        settings.pop("scenario_profiles", None)
    settings["scenario_id_high_water"] = max(settings.get("scenario_id_high_water", 0),
                                             *(int(identifier[1]) for identifier in identifiers.values()))
    items = read_services(normalize=False)
    kept = [row for row in items if scenario_owner(row) not in identifiers]
    if len(kept) != len(items):
        write_services(kept, assign_ids=False)
        retained = {name for row in kept for name in row.get("geo_sets", [])}
        remove_providers({name for row in items for name in row.get("geo_sets", [])} - retained)
    write_settings(settings)


def next_scenario_key(settings):
    last_existing = max((index for index, _ in user_scenarios(settings)), default=0)
    number = max(last_existing, settings.get("scenario_id_high_water", 0)) + 1
    key = f"scenario-{number}"
    if not USER_SCENARIO.fullmatch(key):
        raise ValueError("Исчерпан диапазон номеров сценариев.")
    return key


def create_profile(data, settings):
    from routing_panel import write_settings

    key = next_scenario_key(settings)
    name = data.get("name", [""])[0].strip()
    if len(name) > 100:
        raise ValueError("Укажите название сценария до 100 символов.")
    baseline = default_fallback(settings, "custom")
    fallback = data.get("fallback", [baseline])[0]
    if fallback not in fallback_routes():
        raise ValueError("Недопустимая группа маршрутизации")
    values = {"base": "custom"}
    if name:
        values["name"] = name
    if fallback != baseline:
        values["fallback"] = fallback
    settings.setdefault("scenario_profiles", {})[key] = values
    write_settings(settings)
    return key


def create_scenario(action, data, settings):
    if action == "scenario_create":
        create_profile(data, settings)
        return SCENARIO_CREATED
    original = data.get("scenario", [""])[0]
    if original.startswith(SCENARIO_PREFIX):
        clone_scenario(settings, original, name=data.get("name", [None])[0], revision=data.get("clone_revision", [""])[0])
    else:
        clone_scenario(settings, original)
    return "Копия сценария сохранена в черновик."


def copy_name(settings, original_name):
    existing = {scenario_name(settings, other).casefold() for other in [*dict(SCENARIOS), *settings.get("scenario_profiles", {})]}
    base = text("Копия") + " · " + original_name
    name = base[:100]
    count = 1
    while name.casefold() in existing:
        count += 1
        suffix = f" {count}"
        name = base[:100-len(suffix)] + suffix
    return name


def clone_scenario(settings, original, *, name=None, revision=None):
    from routing_panel import write_settings
    from service_routes_panel import read_services, write_services
    from geodata_service_files import clone_provider, remove_providers

    if original.startswith(SCENARIO_PREFIX):
        from proxy_manager import read as read_proxies
        from scenario_subscription_clone import prepare

        source = prepare(read_proxies(), original)
        if revision != source.revision:
            raise ValueError("Сценарий подписки изменился. Откройте клонирование заново.")
        values, copies = source.values, source.rules
        original_name = source.name
    else:
        original = scenario_id(original, settings)
        values = deepcopy(profile(settings, original))
        values["base"] = scenario_kind(settings, original)
        original_name = scenario_name(settings, original)
        copies = None
    key = next_scenario_key(settings)
    profiles = settings.setdefault("scenario_profiles", {})
    if name is None:
        name = copy_name(settings, original_name)
    else:
        name = name.strip() if isinstance(name, str) else ""
        if not name or len(name) > 100:
            raise ValueError("Укажите название сценария до 100 символов.")
    values["name"] = name
    items = read_services()
    if copies is None:
        copies = [deepcopy(row) for row in service_rows(items, settings, scenario=original) if scenario_owner(row) == original]
    providers = {}
    try:
        for row in copies:
            row.update(id=uuid.uuid4().hex, quick_scenario=key)
            if not row.get("scenario_custom"):
                row.setdefault("scenario_rule", row["name"].casefold())
            if "geo_sets" in row:
                for provider in row["geo_sets"]:
                    if provider not in providers:
                        providers[provider] = clone_provider(provider)
                row["geo_sets"] = [providers[provider] for provider in row["geo_sets"]]
        profiles[key] = values
        write_settings(settings)
        if copies:
            write_services([*items, *copies])
    except Exception:
        remove_providers(providers.values())
        raise
    return key


def verify_source_token(form):
    from geodata_panel import TOKEN

    token = form.get("token", [""])[0]
    if not secrets.compare_digest(token.encode(), TOKEN.encode()):
        raise ValueError("Обновите вкладку GeoDAT и повторите действие.")


def rule_uses_source(rule, sid, kind, sources):
    from service_routes_panel import geo_sources

    identity = source_key(kind, sid, sources)
    return any(source_key(kind, "catalog-index" if ref["id"] in {"meta:geosite", "meta:geoip"} else ref["id"], sources)
               == identity for ref in geo_sources(rule))


def save_source(action, data):
    from geodata_panel import entries, index_source, parse_source_mirrors, register_source, source_url, update_source_mirrors
    from geodata_transport import validate
    from routing_panel import read_settings, write_settings
    from service_routes_panel import read_services

    verify_source_token(data)
    key = scenario_id(data.get("scenario", [""])[0])
    settings = read_settings()
    items = read_services()
    kind = scenario_kind(settings, key)
    sources = scenario_sources(kind, entries())
    members = sources_for(key, sources, items, settings)
    sources["catalog-index"] = index_source()
    geodata = settings.setdefault("scenario_profiles", {}).setdefault(key, {}).setdefault("geodata", {})
    overrides = geodata.setdefault("sources", {})
    if legacy := geodata.pop("route", ""):
        for sid in members:
            if sources[sid].get("url"):
                overrides.setdefault(source_key(kind, sid, sources), source_override({"sources": overrides}, sid, sources, kind) or legacy)
    included = set(geodata.get("included", ()))
    excluded = set(geodata.get("excluded", ()))
    names = geodata.setdefault("names", {})
    sid = data.get("id", [""])[0]
    replacement = None
    mirror_update = None
    route = data.get("route", [""])[0]
    if route:
        validate(route)
    if action == "scenario_geodata_add":
        if not sid:
            name, url = (data.get(field, [""])[0].strip() for field in ("name", "url"))
            mirrors = parse_source_mirrors(data.get("mirrors", [""])[0], url)
            sid = register_source(name, url, reuse=True, scenario_created=True, mirrors=mirrors)
            sources.update(entries())
            names[source_key(kind, sid, sources)] = name
        if sid not in sources:
            raise ValueError("Источник GeoDAT больше не найден.")
        included.add(sid)
        excluded.discard(source_key(kind, sid, sources))
    elif sid not in members:
        raise ValueError("Источник GeoDAT больше не найден.")
    else:
        identity = source_key(kind, sid, sources)
        source = sources[sid]
        pending = pending_exception_rules(key, items, sources, settings)
        used = [row for row in [*items, *pending] if scenario_owner(row) == key and rule_uses_source(row, sid, kind, sources)]
        if action == "scenario_geodata_remove":
            if used:
                raise ValueError(f'GeoDAT используется в правиле «{used[0]["name"]}». Сначала уберите источник из правила.')
            excluded.add(identity)
            included.discard(sid)
            overrides.pop(identity, None)
            overrides.pop(sid, None)
            names.pop(identity, None)
        elif action == "scenario_geodata_edit":
            name = data.get("name", [""])[0].strip()
            if not 1 <= len(name) <= 100:
                raise ValueError("Укажите название источника.")
            if sid != "catalog-index" and source.get("url"):
                url = source_url(data.get("url", [""])[0])
                editing_mirrors = data.get("mirrors_present") == ["1"]
                mirrors = parse_source_mirrors(
                    data.get("mirrors", [""])[0] if editing_mirrors else source.get("mirrors", ()), url)
                is_preset = sid.startswith("preset-source:")
                if url != source["url"] or (is_preset and mirrors):
                    replacement = register_source(name, url, reuse=True, scenario_created=True, mirrors=mirrors)
                    sources.update(entries())
                    excluded.add(identity)
                    included.discard(sid)
                    names.pop(identity, None)
                    if not route:
                        route = source_route(sid, sources, settings, key) or source.get("route", "DIRECT")
                    overrides.pop(identity, None)
                    overrides.pop(sid, None)
                    included.add(replacement)
                    excluded.discard(source_key(kind, replacement, sources))
                    sid = replacement
                elif editing_mirrors and not is_preset:
                    mirror_update = mirrors
            names[source_key(kind, sid, sources)] = name
        elif action != "scenario_geodata_route":
            raise ValueError("Неизвестное действие GeoDAT.")
    if action != "scenario_geodata_remove" and route and sources[sid].get("url"):
        overrides[source_key(kind, sid, sources)] = route
    geodata.update(included=sorted(included), excluded=sorted(excluded))
    write_settings(settings)
    if replacement and used:
        replace_source(kind, identity, sid, sources, items, pending, used)
    if mirror_update is not None:
        update_source_mirrors(sid, mirror_update)
    return "Источники GeoDAT сценария сохранены в черновик."


def replace_source(kind, old, new, sources, items, pending, used):
    from geodata_service_files import remove_providers
    from service_routes_panel import append_geo_sources, geo_sources, write_services

    created, obsolete = [], []
    try:
        for row in used:
            refs = [{**{k: v for k, v in ref.items() if k != "source_file"}, "id": new}
                    if source_key(kind, ref["id"], sources) == old else ref for ref in geo_sources(row)]
            refs = list({(ref["id"], ref["category"].casefold()): ref for ref in refs}.values())
            if row.get("scenario_deferred"):
                row["geo_sources"] = refs
            else:
                obsolete.extend(row.get("geo_sets", []))
                append_geo_sources(row, refs, lambda _message: None, created, replace=True)
                if row.get("scenario_rule"):
                    row["scenario_geo_configured"] = True
        write_services([*items, *pending])
    except Exception:
        remove_providers(created)
        raise
    remove_providers(set(obsolete) - set(created))


def select(name, choices, current, *, label=None):
    attrs = f' aria-label="{escape(label)}"' if label else ""
    options = "".join(f'<option value="{escape(value)}"{" selected" if value == current else ""}>'
                      f'{escape(title)}</option>' for value, title in choices)
    return f'<select name="{escape(name)}"{attrs}>{options}</select>'


def fallback_routes():
    return FALLBACK_ROUTES


def member_route(key, sid):
    from configuration_draft import preview
    from geodata_panel import entries
    from routing_panel import read_settings, resolve_target
    from service_routes_panel import read_services

    if not key:
        return None
    scenario_id(key)
    with preview():
        settings = read_settings()
        kind = scenario_kind(settings, key)
        sources = scenario_sources(kind, entries())
        if sid not in sources_for(key, sources, read_services(), settings):
            raise ValueError("Добавьте источник GeoDAT в сценарий.")
        route = source_route(sid, sources, settings, key)
        return resolve_target(route) if route else None


def check_source(form):
    from configuration_draft import preview
    from geodata_panel import ROOT, entries, index_source
    from geodata_search import probe_source_size
    from geodata_transport import connection_for, validate
    from routing_panel import read_settings, resolve_target
    from service_routes_panel import read_services

    verify_source_token(form)
    key = scenario_id(form.get("scenario", [""])[0])
    sid = form.get("id", [""])[0]
    with preview():
        settings = read_settings()
        kind = scenario_kind(settings, key)
        sources = scenario_sources(kind, entries())
        if sid not in sources_for(key, sources, read_services(), settings):
            raise ValueError("Источник GeoDAT больше не найден.")
        source = index_source() if sid == "catalog-index" else sources.get(sid, {})
        if not source.get("url"):
            if not source.get("file"):
                raise ValueError("Источник GeoDAT больше не найден.")
            return (ROOT / source["file"]).stat().st_size
        route = form.get("route", [""])[0] or source_route(sid, sources, settings, key) or source.get("route", "DIRECT")
        validate(route)
        vpn_required = kind in VPN_EXCEPTIONS and route != "DIRECT"
        route = resolve_target(route)
    node_dns = None
    if kind == "whitelist" and vpn_required:
        from dns_panel import routeros_upstream_dns
        node_dns = routeros_upstream_dns()
    with connection_for(route, vpn_required=vpn_required, node_dns=node_dns) as connect:
        return probe_source_size(source, connect)


def render_subscription_rows(active, selected, db):
    from provider_priority import scenario_id as profile_scenario_id
    from vpn_provider_scenario import scenario_summary
    from vpn_provider_scenario_ui import editor_url, target_label

    subscriptions = db.get("subscriptions", {})
    overrides = db.get("balance_overrides", {})
    rows = []
    for node in db.get("nodes", ()):
        subscription = subscriptions.get(node.get("subscription"))
        if not node.get("provider_profile") or subscription is None:
            continue
        channel = node["proxy"]["name"]
        key = profile_scenario_id(node)
        subscription_name = subscription["name"]
        name, target, fallback = scenario_summary(node, subscription_name=subscription_name)
        if key == active:
            status = f'<span class="scenario-active">{text("Основной")}</span>'
        elif key == selected:
            status = escape(text("Выбран в черновике"))
        elif subscription.get("balance_paused") or not overrides.get(channel, node.get("balance", True)):
            status = escape(text("Отключено"))
        else:
            status = ""
        url = escape(editor_url(channel, return_to_scenarios=True), quote=True)
        clone = editor_link("clone-" + key, text("Клонировать"), button=True)
        rows.append(
            f'<tr><td><a class="rule-name-link" href="{url}" data-scenario-editor aria-haspopup="dialog">{escape(name)}</a>'
            f'<small class="scenario-list-note">{text("Подписка")} · {escape(subscription_name)}</small></td>'
            f'<td>{status}</td><td>{escape(target_label(target, fallback))}</td><td><div class="scenario-actions">{clone}</div></td></tr>'
        )
    return '<tbody>' + "".join(rows) + '</tbody>' if rows else ""


def render_list(settings, items, label, pairs=None, *, db=None):
    active, selected = selection(settings, db, include_profile=db is not None)
    pairs = configured_scenario_pairs() if pairs is None else pairs
    available = list_keys(settings, items, active, selected)
    grouped = owned_scenarios(pairs)
    deletable = {key for key in available if key not in grouped and USER_SCENARIO.fullmatch(key)}

    def row(key, group):
        active_label = text("Активен" if group else "Основной")
        status = f'<span class="scenario-active">{active_label}</span>' if key == active else ""
        if key == selected and key != active:
            status = escape(text("Выбран в черновике"))
        name = scenario_name(settings, key)
        link = editor_link(key, name)
        if group:
            role = text("Основной сценарий" if key == group.primary else "Резервный сценарий")
            link += f'<small class="scenario-list-note">{escape(role)}</small>'
        clone = ('<form method="post">' + field("action", "scenario_clone") + field("scenario", key)
                 + f'<button type="submit">{text("Клонировать")}</button></form>')
        delete = scenario_delete_button(key, name) if key in deletable else ""
        route = fallback_target(settings, key)
        display = "DIRECT" if route == "DIRECT" else label(route)
        return (f'<tr><td>{link}</td><td>{status}</td><td>{escape(display)}</td>'
                f'<td><div class="scenario-actions">{clone}{delete}</div></td></tr>')

    sections = ['<tbody>' + "".join(row(key, None) for key in available if key not in grouped) + '</tbody>']
    for pair in pairs:
        members = (pair.primary, pair.reserve)
        edit_key = 'failover-' + pair.task_id
        rows_id = escape('scenario-pair-' + pair.task_id, quote=True)
        expanded = pair.owned and (active in members or selected in members)
        status = escape(text("Включено" if pair.enabled else "Отключено"))
        if pair.owned:
            content = "".join(row(key, pair) for key in members if key in available)
        else:
            content = '<tr><td colspan="4" class="scenario-pair-note">' + escape(text(
                "Откройте редактирование и сохраните группу, чтобы создать копии сценариев.")) + '</td></tr>'
        delete = scenario_delete_button(pair.task_id, pair.name, failover="owned" if pair.owned else "linked")
        sections.append(
            '<tbody><tr><th class="scenario-pair-heading" colspan="4" scope="rowgroup">'
            '<div class="scenario-pair-bar">'
            f'<button type="button" class="scenario-pair-toggle" data-scenario-pair-toggle aria-controls="{rows_id}"'
            f' aria-expanded="{str(expanded).lower()}">{escape(pair.name)}</button>'
            f'<span>{status}</span>{editor_link(edit_key, text("Редактировать"))}{delete}'
            '</div></th></tr></tbody>'
            f'<tbody id="{rows_id}" class="scenario-pair"{"" if expanded else " hidden"}>'
            + content + '</tbody>'
        )
    if db is not None:
        sections.append(render_subscription_rows(active, selected, db))
    actions = ('<div class="scenario-new-actions">'
               + editor_link("new", text("Новый сценарий"), button=True)
               + editor_link("failover-new", text("Новое автопереключение"), button=True) + '</div>')
    return (text('<div class="panel scenario-list"><table><thead><tr><th>Сценарий</th><th>Статус</th>'
                 '<th>Маршрут по умолчанию</th><th>Действия</th></tr></thead>')
            + "".join(sections) + '</table>' + actions + '</div>'
            + (scenario_delete_dialog() if deletable or pairs else ""))


def render_rules_table(rows, fallback, fallback_order, add_action, *, body_id=""):
    body = f'<tbody id="{escape(body_id, quote=True)}">' if body_id else '<tbody>'
    caption = escape(text("Маршрут по умолчанию"), quote=True)
    via = escape(text("Через контейнер"))
    return ('<div id="scenario-rule-results" class="panel">'
            + f'<div class="scenario-toolbar"><h2>{text("Правила")}</h2>{add_action}</div>'
            + text('<table><thead><tr><th>Порядок</th><th>Правило</th><th>Записей</th><th>Маршрут</th><th>Состояние</th><th>Действия</th></tr></thead>')
            + body + "".join(rows) + '</tbody><tfoot>'
            + f'<tr><td>{fallback_order}</td><td colspan="2"><strong title="{caption}">0.0.0.0/0</strong>'
            f'<small class="scenario-fallback-capture">RouterOS · {via}</small></td><td colspan="3">{fallback}</td></tr>'
            + '</tfoot></table></div>')


def render_rules(key, settings, items, sources, label, fallback):
    from service_routes_panel import service_edit_url, service_rule_count

    scoped = [row for row in service_rows(items, settings, scenario=key) if scenario_owner(row) == key]
    scoped += pending_exception_rules(key, items, sources, settings)
    rows = []
    for position, row in enumerate(scoped):
        ident = row.get("id") or "name:" + row["name"]
        common = field("service_id", ident) + field("owner_scenario", key)
        moves = []
        for name, arrow, boundary in (("up", "↑", position == 0), ("down", "↓", position + 1 == len(scoped))):
            direction = text("Переместить выше" if name == "up" else "Переместить ниже")
            moves.append('<form method="post">' + common + field("action", "service_move") + field("direction", name)
                         + f'<button type="submit" aria-label="{escape(direction)}"{" disabled" if boundary else ""}>{arrow}</button></form>')
        enabled = bool(row.get("enabled", True))
        state = text("Включено" if enabled else "Отключено")
        state_class = "state-on" if enabled else "state-off"
        toggle = ('<form method="post">' + common + field("action", "service_toggle")
                  + f'<button type="submit" class="state-toggle {state_class}" aria-pressed="{str(enabled).lower()}">{state}</button></form>')
        delete = ('<form method="post">' + common + field("action", "service_delete")
                  + f'<button type="submit" class="danger">{text("Удалить")}</button></form>')
        url = service_edit_url(row).replace("#service-editor", "&owner_scenario=" + key + "#service-editor")
        count = "—" if row.get("scenario_deferred") else service_rule_count(row)
        rows.append(f'<tr><td><div class="rule-order"><span>{position + 1}</span>{"".join(moves)}</div></td>'
                    f'<td><a class="rule-name-link" href="{escape(url)}">{escape(row["name"])}</a></td>'
                    f'<td>{count}</td><td>{escape(label(row.get("target", "SELECTOR")))}</td><td>{toggle}</td><td>{delete}</td></tr>')
    url = escape("/?" + urlencode({"tab": "services", "owner_scenario": key}) + "#service-editor")
    add_action = f'<a class="action-button" href="{url}">{text("Создать правило")}</a>'
    return render_rules_table(rows, fallback, len(rows) + 1, add_action)


def render_sources(key, settings, items, sources, label):
    from geodata_panel import TOKEN, index_source, source_row, source_table
    from geodata_transport import routes

    geodata = profile(settings, key).get("geodata", {})
    kind = scenario_kind(settings, key)
    sources = scenario_sources(kind, sources)
    ids = sources_for(key, sources, items, settings)
    sources["catalog-index"] = index_source()
    available = [(route, label(route)) for route in dict.fromkeys(["DIRECT", "SELECTOR", *routes()])]
    shared_fields = field("scenario", key) + field("token", TOKEN)
    rows, route_forms = [], []
    for sid in sorted(ids, key=lambda sid: sources[sid]["name"].casefold()):
        item = sources[sid]
        name = geodata.get("names", {}).get(source_key(kind, sid, sources), item["name"])
        route = "—"
        selected = source_route(sid, sources, settings, key) or item.get("route", "DIRECT")
        if item.get("url"):
            options = available if selected in dict(available) else [*available, (selected, label(selected))]
            form_id = "scenario-source-route-" + sid
            route = select("route", options, selected, label=text("Маршрут загрузки") + " · " + name)
            route = route.replace("<select ", f'<select form="{escape(form_id)}" onchange="this.form.requestSubmit()" ', 1)
            route_forms.append(f'<form id="{escape(form_id)}" method="post">' + shared_fields
                               + field("action", "scenario_geodata_route") + field("id", sid) + "</form>")
        record = {"name": name, "url": item.get("url") or "", "mirrors": item.get("mirrors", []),
                  "editableURL": bool(item.get("url")) and sid != "catalog-index"}
        check = (f'<button type="button" data-scenario-source="{escape(sid)}" '
                 f'data-source-record="{escape(json.dumps(record, ensure_ascii=False))}">{text("Проверить")}</button>')
        remove = ('<form method="post">' + shared_fields + field("action", "scenario_geodata_remove") + field("id", sid)
                  + f'<button type="submit" class="danger">{text("Удалить")}</button></form>')
        actions = ('<div class="scenario-source-actions">' + check + remove
                   + '<span class="scenario-source-status" role="status"></span></div>')
        rows.append(source_row({**item, "name": name}, route, actions, name_link="#scenario-geodata-edit"))
    library = sorted(((sid, item["name"]) for sid, item in sources.items() if not sid.startswith("preset-source:")
                      and (item.get("url") or item.get("file")) and sid not in ids),
                     key=lambda item: item[1].casefold())
    choose = select("id", [*library, ("", text("Новый HTTPS-источник"))], library[0][0] if library else "",
                    label=text("Источник GeoDAT"))
    mirrors = text('<label data-scenario-source-mirrors>Зеркала HTTPS<textarea name="mirrors" rows="3" '
                   'spellcheck="false"></textarea><small class="hint">По одному адресу на строку.</small></label>')
    add = (
        '<dialog id="scenario-geodata-add" class="rule-editor-dialog scenario-geodata-dialog" aria-labelledby="scenario-geodata-add-heading">'
        + f'<h2 id="scenario-geodata-add-heading">{text("Добавить GeoDAT")}</h2><form method="post">'
        + shared_fields + field("action", "scenario_geodata_add")
        + f'<label>{text("Источник GeoDAT")}{choose}</label>'
        + text('<div data-scenario-new-source><label>Название<input name="name" maxlength="100"></label>'
               '<label>HTTPS-адрес<input name="url" type="url" maxlength="4096"></label>')
        + mirrors + '</div>'
        + text('<div class="rule-editor-actions"><button type="button" data-close-scenario-dialog>Отмена</button>'
               '<button type="submit">Добавить</button></div></form></dialog>'))
    edit = (
        '<dialog id="scenario-geodata-edit" class="rule-editor-dialog scenario-geodata-dialog" aria-labelledby="scenario-geodata-edit-heading">'
        + f'<h2 id="scenario-geodata-edit-heading">{text("Редактировать GeoDAT")}</h2><form method="post">'
        + shared_fields + field("action", "scenario_geodata_edit") + field("id", "")
        + field("mirrors_present", "1")
        + text('<label>Название<input name="name" required maxlength="100"></label>'
               '<label data-scenario-source-url>HTTPS-адрес<input name="url" type="url" maxlength="4096"></label>')
        + mirrors
        + text('<p class="hint" data-scenario-mirrors-shared>Список зеркал обновляется сразу для всех сценариев, использующих источник.</p>'
               '<div class="rule-editor-actions"><button type="button" data-close-scenario-dialog>Отмена</button>'
               '<button type="submit">Сохранить</button></div></form></dialog>'))
    return (
        f'<section class="panel" id="scenario-geodata-sources" data-probe-token="{escape(TOKEN)}" data-scenario="{escape(key)}">'
        + f'<div class="scenario-toolbar"><h2>GeoDAT</h2><button type="button" data-add-scenario-source>{text("Добавить GeoDAT")}</button></div>'
        + (source_table(rows) if rows else f'<p class="hint">{text("У сценария пока нет источников GeoDAT.")}</p>')
        + "".join(route_forms) + add + edit + '</section>'
    )


def scenario_header(settings, key, *, part_of_failover=False):
    creating = key == "new"
    action = "scenario_create" if creating else "scenario_save"
    value = "" if creating or (USER_SCENARIO.fullmatch(key) and not profile(settings, key).get("name")) else scenario_name(settings, key)
    placeholder = scenario_name(settings, next_scenario_key(settings) if creating else key)
    name = (f'<input name="name" maxlength="100" aria-label="{text("Название сценария")}"'
            f' placeholder="{escape(placeholder)}" value="{escape(value)}">')
    delete_button = ""
    delete_form = ""
    if not creating and not part_of_failover:
        if USER_SCENARIO.fullmatch(key):
            delete_button = scenario_delete_button(key, scenario_name(settings, key))
            delete_form = scenario_delete_dialog()
        else:
            delete_button = f'<button type="button" class="danger" disabled>{text("Удалить")}</button>'
    actions = ('<div class="scenario-actions">' + delete_button +
               f'<button type="button" data-scenario-dismiss>{text("Отмена")}</button>'
               f'<button type="submit">{text("Сохранить")}</button></div>')
    content = '<div class="scenario-toolbar scenario-name-toolbar">' + name + actions + '</div>'
    return (
        '<form method="post" id="scenario-settings-form" class="panel scenario-settings-panel">'
        + field("action", action) + field("scenario", key) + content
        + '<p id="scenario-save-message" role="alert" hidden></p></form>' + delete_form
    )


def render_editor(key, settings, items, sources, label, *, part_of_failover=False):
    from dns_panel import read_settings as read_dns, route_choices, scenario_fake_ip
    from dns_table_ui import render_settings

    values = profile(settings, key)
    selected = fallback_target(settings, key)
    choices = [(route, label(route)) for route in fallback_routes()]
    fallback = select("fallback", choices, selected, label=text("Маршрут по умолчанию"))
    fallback = fallback.replace("<select ", '<select form="scenario-settings-form" ', 1)
    rules = render_rules(key, settings, items, sources, label, fallback)
    settings_form = scenario_header(settings, key, part_of_failover=part_of_failover)
    kind = scenario_kind(settings, key)
    geodata = render_sources(key, settings, items, sources, label)
    dns = values.get("dns")
    reset = ('<form method="post">' + field("action", "scenario_dns_reset") + field("scenario", key)
             + f'<button type="submit">{text("Использовать общие DNS")}</button></form>') if dns else ""
    inherited_dns = read_dns(shared=True)
    inherited_dns = {**inherited_dns, "fake_ip": scenario_fake_ip(settings, inherited_dns, scenario=key)}
    if not dns and kind == "whitelist":
        inherited_dns.pop("groups", None)
        inherited_dns["servers"] = [
            {"id": "whitelist-" + host, "name": label, "address": f"https://{host}/dns-query", "route": "SELECTOR", "enabled": True}
            for host, label in (("1.1.1.1", "Cloudflare"), ("8.8.8.8", "Google"))
        ]
    name = text("Новый сценарий") if key == "new" else scenario_name(settings, key)
    fields = (settings_form + geodata + rules + render_settings(dns or inherited_dns, route_choices(), scenario=key,
                                                                scenario_name=name)
              + reset + render_tasks(key))
    if key == "new":
        return fields
    from scenario_json_ui import render_tabs
    from scenario_manual_json import document

    return render_tabs(key, fields, document(key, settings, items, sources),
                       action="scenario_json_save", inputs={"scenario": key})


def render_tasks(key):
    from configuration_draft import applied
    from scheduler import SCHEDULER

    create_label = text("Создать задачу")
    create = f'<button type="button" disabled>{create_label}</button>'
    with applied():
        try:
            scenario_id(key)
        except ValueError:
            pass
        else:
            url = escape("/?" + urlencode({"tab": "scheduler", "create_scenario": key}), quote=True)
            create = f'<a class="action-button" href="{url}" target="_blank" rel="noopener">{create_label}</a>'
    tasks = [] if key == "new" else SCHEDULER.owned_scenario_tasks(key)
    rows = []
    for task_id, name, status in tasks:
        url = escape("/?" + urlencode({"tab": "scheduler", "edit": task_id}), quote=True)
        rows.append(f'<li><a href="{url}" target="_blank" rel="noopener">{escape(name)}</a>'
                    f'<span>{text(status)}</span></li>')
    content = ('<ul class="scenario-task-list">' + "".join(rows) + '</ul>' if rows else
               f'<p class="hint">{text("Нет связанных задач.")}</p>')
    return ('<section class="panel" id="scenario-tasks">'
            f'<div class="scenario-toolbar"><h2>{text("Задачи")}</h2>{create}</div>{content}</section>')


def render(params=None, *, embedded=False):
    from geodata_panel import entries
    from proxy_manager import read as read_proxies
    from routing_panel import read_settings
    from scenario_failover_ui import render_editor as render_failover_editor
    from service_routes_panel import ROUTE_LABELS, read_services
    from vpn_balancers import route_labels

    settings, items, sources = read_settings(), read_services(), entries()
    db = read_proxies()
    labels = route_labels(db)
    def label(route):
        return labels.get(route, text(ROUTE_LABELS.get(route, route.removeprefix("CHANNEL-"))))

    edit = (params or {}).get("edit", [""])[0]
    pairs = configured_scenario_pairs()
    failover_id = edit.removeprefix("failover-") if edit.startswith("failover-") else None
    valid_failover = edit == "failover-new" or any(pair.task_id == failover_id for pair in pairs)
    valid_edit = edit == "new" or edit in dict(SCENARIOS) or edit in settings.get("scenario_profiles", {})
    cloning = edit.startswith("clone-" + SCENARIO_PREFIX)
    if embedded and cloning:
        from scenario_subscription_clone import render_preview
        content = render_preview(settings, db, edit.removeprefix("clone-"), label)
    elif embedded and valid_failover:
        content = render_failover_editor(settings, items, pairs, None if edit == "failover-new" else failover_id)
    elif embedded and valid_edit:
        content = render_editor(edit, settings, items, sources, label, part_of_failover=edit in owned_scenarios(pairs))
    elif embedded:
        content = f'<p role="alert">{text("Сценарий не найден.")}</p>'
    else:
        help_text = text("Выбранный сценарий сохраняется в черновик. Для его включения нажмите «Применить конфигурацию».")
        content = render_list(settings, items, label, pairs, db=db) + f'<p class="hint">{escape(help_text)}</p>'
    open_editor = " data-open-scenario-editor" if (valid_edit or valid_failover or cloning) and not embedded else ""
    return (
        '<!doctype html><html lang="ru"><head><meta charset="utf-8">'
        '<meta name="viewport" content="width=device-width,initial-scale=1">'
        '<title>Universal VPN Core</title><style></style></head>'
        f'<body{open_editor}>' + content + '</body></html>'
    )
