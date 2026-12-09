from ui_i18n import text as _ui, message as _ui_message
"""Paginated IPv4 route listing with rule ownership and explicit manual targets."""
import html
import ipaddress
import json
import os
import subprocess
import tempfile
from itertools import chain, islice
from urllib.parse import urlencode

PAGE_SIZE = 25
ROUTE_STYLES = """
.routes-table{width:100%;border-collapse:collapse}
.routes-table th,.routes-table td{text-align:left;padding:10px;vertical-align:middle}
.routes-table select{max-width:240px;min-width:160px;margin:0}
.route-row-actions{display:flex;gap:6px}
.routes-scroll{overflow:auto}
.routes-search,.route-add-form{display:flex;align-items:center;gap:8px;flex-wrap:wrap;margin:16px 0}
.routes-search input:not([type=hidden]){flex:1;min-width:180px}
.route-add-form input:not([type=hidden]){flex:1;min-width:170px}
:is(.routes-search,.route-add-form) :is(input,select,button){height:40px;box-sizing:border-box;margin:0}
"""


def escape(value):
    return html.escape(str(value), quote=True)


def route_url(**params):
    return "/?" + escape(urlencode({"tab": "routes", **params}))


def route_tabs(container):
    return (
        '<nav class="unified-tabs" aria-label="' + _ui('Таблицы маршрутов') + '">'
        '<a href="' + route_url() + '"' + ('' if container else ' class="active" aria-current="page"') + '>RouterOS</a>'
        '<a href="' + route_url(route_view="container") + '"' + (' class="active" aria-current="page"' if container else '') +
        '>' + _ui('Внутри контейнера') + '</a></nav>'
    )


def route_label(route):
    from service_routes_panel import ROUTE_LABELS

    if route == 'DIRECT':
        return _ui('Через RouterOS (DIRECT)')
    return _ui(ROUTE_LABELS[route]) if route in ROUTE_LABELS else route.removeprefix('CHANNEL-')


def scenario_link(settings, owner):
    from scenario_panel import editor_link, scenario_name

    return editor_link(owner, scenario_name(settings, owner)) if owner else '—'


def rule_link(item, label, owner):
    from scenario_panel import editor_link
    from service_routes_panel import service_edit_url

    if owner:
        return editor_link(owner, label, service_id=item.get('id') or 'name:' + item['name'])
    return f'<a href="{escape(service_edit_url(item))}" aria-haspopup="dialog">{escape(label)}</a>'


def route_query(query):
    try:
        return ipaddress.ip_network(query, strict=False)
    except ValueError:
        return None


def route_page(params):
    try:
        return max(1, int(params.get('page', ['1'])[0]))
    except ValueError:
        return 1


def route_search(query, filters, *, container=False):
    hidden = '<input type="hidden" name="tab" value="routes">'
    if container:
        hidden += '<input type="hidden" name="route_view" value="container">'
    reset_url = route_url(route_view='container') if container else route_url()
    return (
        '<form method="get" class="routes-search" action="/">' + hidden
        + '<input name="q" value="' + escape(query)
        + _ui('" placeholder="IP, сеть или название" aria-label="Поиск маршрута">') + filters
        + _ui('<button>Найти</button><a class="reset-button" href="') + reset_url
        + _ui('">Сбросить поиск</a></form>')
    )


def route_pagination(page, *, has_next, total=None, **params):
    links = []
    if page > 1:
        links.append('<a href="' + route_url(page=page - 1, **params) + '">' + _ui('Назад') + '</a>')
    label = _ui('Страница ') + str(page)
    if total is not None:
        label += _ui(' из ') + str(total)
    links.append(label)
    if has_next:
        links.append('<a href="' + route_url(page=page + 1, **params) + '">' + _ui('Вперёд') + '</a>')
    return '<p>' + ' · '.join(links) + '</p>'


DESTINATION_NETWORK = {"IP-CIDR", "GEOIP"}


def network_conditions(tree):
    """Find explicit IPv4 destinations and keep any restrictions attached to them."""
    kind = tree["kind"]
    if kind in DESTINATION_NETWORK:
        yield tree, None
    elif kind == "OR":
        for child in tree["children"]:
            yield from network_conditions(child)
    elif kind == "AND":
        # A required destination bounds the entire conjunction; display its other
        # conditions alongside the prefix instead of treating it as unconditional.
        for child in tree["children"]:
            if child["kind"] in DESTINATION_NETWORK:
                yield child, tree
                break


def destination_networks(item, geo_sources):
    from vpn_profile_runtime import cached_geoip_networks

    tree = item.get("conditions")
    if not tree:
        for value in service_networks(item):
            yield value, None
        return
    for leaf, restriction in network_conditions(tree):
        if leaf["kind"] == "GEOIP":
            for value in cached_geoip_networks(leaf["value"], geo_sources=geo_sources):
                yield value, restriction
        else:
            yield leaf["value"], restriction


def container_networks(items, exported, query, errors, profile):
    """Stream destination rows in rule order, including GeoIP prefixes on demand."""
    from service_rule_conditions import expression

    search = route_query(query)
    if search is not None and search.version != 4:
        return
    seen = set()
    for row, from_profile in items:
        name = profile_rule_name(row) if from_profile else row["name"]
        target = row["target_label"] if from_profile else route_label(row.get("target") or "SELECTOR")
        labels = (name, target, profile["name"]) if from_profile else (name, target)
        name_matches = any(query in label.casefold() for label in labels)
        sources = profile.get("geo_sources") if from_profile else None
        try:
            for value, restriction in destination_networks(row, sources):
                net = ipaddress.ip_network(value, strict=False)
                if net.version != 4 or (not from_profile and not restriction and str(net) in exported):
                    continue
                if search is not None and not net.overlaps(search):
                    continue
                if search is None and not name_matches and query not in str(net):
                    continue
                key = (net, expression(restriction, limit=None) if restriction else None)
                if key in seen:
                    continue
                seen.add(key)
                yield net, restriction, name, target, row, from_profile
        except (ValueError, OSError, subprocess.SubprocessError) as exc:
            errors.append(str(exc))


def profile_rule_name(row):
    categories = [leaf["value"] for leaf, _ in network_conditions(row["conditions"])
                  if leaf["kind"] == "GEOIP"]
    if categories:
        return "GeoIP · " + ", ".join(dict.fromkeys(categories))
    return f'{_ui("Правило")} {row["position"]}'


def profile_scenario_link(profile, label, *, rule=None):
    from vpn_provider_scenario_ui import editor_url

    rule = rule or {}
    url = escape(editor_url(profile["channel"], return_tab="routes", rule_index=rule.get("editor_index"),
                            revision=rule.get("editor_revision")))
    return f'<a href="{url}" data-scenario-editor aria-haspopup="dialog">{escape(label)}</a>'


def applied_capture_link():
    from configuration_draft import applied
    from provider_priority import active_profile
    from routing_panel import read_settings
    from transit_mode import capture_mode
    from vpn_provider_scenario import scenario_name

    with applied():
        if capture_mode(check_networks=False) != "main":
            return None
        settings = read_settings()
        node = active_profile(settings)
        if node:
            return profile_scenario_link({"channel": node["proxy"]["name"]}, scenario_name(node))
        return scenario_link(settings, settings.get("quick_scenario") or "custom")


def render_container(params):
    import router_routes as rr
    from quick_report import service_destinations
    from quick_scenarios import fallback_target, scenario_owner
    from routing_panel import read_settings
    from service_network_policy import draft_rules, has_networks
    from service_rule_conditions import available
    from service_routes_panel import render_condition_summary

    settings = read_settings()
    errors = []
    try:
        profile = rr.profile_match_routes(settings, editor_links=True)
    except (ValueError, OSError) as exc:
        profile = None
        errors.append(str(exc))
    rules = {}
    for item in draft_rules():
        try:
            if (not item.get('enabled', True) or item.get('target') == 'PASS'
                    or (profile and scenario_owner(item))):
                continue
            if tree := item.get('conditions'):
                display = available(tree) and any(network_conditions(tree))
            else:
                display = item.get('target') != 'DIRECT' and has_networks(item)
            if display:
                rules[item.get('id') or 'name:' + item['name']] = item
        except (ValueError, OSError) as exc:
            errors.append(str(exc))
    profile_rows = {}
    fallback = None
    seen_matches = set()
    for row in profile["rows"] if profile else ():
        if row["fallback"]:
            fallback = row
        elif row.get("conditions") and any(network_conditions(row["conditions"])):
            match = row.get("match") or json.dumps(row["conditions"], sort_keys=True)
            if match not in seen_matches:
                seen_matches.add(match)
                profile_rows[f'profile:{profile["channel"]}:{row["position"]}'] = row
    selected = params.get('rule', [''])[0]
    if selected not in rules and selected not in profile_rows:
        selected = ''
    query = params.get('q', [''])[0].strip().casefold()
    page = route_page(params)
    profile_options = ((key, f'{profile["name"]} · {profile_rule_name(row)}') for key, row in profile_rows.items())
    native_options = ((key, item["name"]) for key, item in rules.items())
    options = '<option value="">' + _ui('Все источники') + '</option>'
    options += ''.join(
        f'<option value="{escape(key)}"{" selected" if key == selected else ""}>{escape(name)}</option>'
        for key, name in chain(profile_options, native_options)
    )
    filters = _ui('<select name="rule" aria-label="Источник">') + options + '</select>'
    native = [item for key, item in rules.items() if not selected or key == selected]
    profile_matches = (row for key, row in profile_rows.items() if not selected or key == selected)
    exported = set()
    if any(not item.get("conditions") for item in native):
        try:
            exported = service_destinations() | {str(rr.FAKE)}
            exported.update(net for net, value in rr.read_targets().items() if value.get('enabled', True))
        except (ValueError, OSError, subprocess.SubprocessError) as exc:
            errors.append(str(exc))
    sources = chain(((item, False) for item in native), ((row, True) for row in profile_matches))
    records = container_networks(sources, exported, query, errors, profile)
    if fallback and not selected and query in ("", "0.0.0.0/0"):
        records = chain(records, (("0.0.0.0/0", None, "", fallback["target_label"], fallback, True),))
    elif not profile and not selected and query in ("", "0.0.0.0/0"):
        owner = settings.get("quick_scenario") or "custom"
        fallback_route = fallback_target(settings, owner)
        if fallback_route != "DIRECT":
            records = chain(records, (("0.0.0.0/0", None, "", route_label(fallback_route),
                                       {"quick_scenario": owner}, False),))
    offset = (page - 1) * PAGE_SIZE
    matches = list(islice(records, offset, offset + PAGE_SIZE + 1))
    rows = []
    for net, restriction, name, target, item, from_profile in matches[:PAGE_SIZE]:
        if from_profile:
            scenario = profile_scenario_link(profile, profile["name"])
            source = profile_scenario_link(profile, name, rule=item) if name else '—'
        else:
            owner = scenario_owner(item)
            scenario = scenario_link(settings, owner)
            source = rule_link(item, name, owner) if name else '—'
        condition = render_condition_summary(restriction)
        rows.append(f'<tr><td>{net}{condition}</td><td>{scenario}</td><td>{source}</td><td>{escape(target)}</td></tr>')
    alert = ''.join('<p role="alert">' + escape(_ui_message(error)) + '</p>' for error in dict.fromkeys(errors))
    empty = _ui('Нет маршрутов по заданному запросу') if rules or profile_rows else _ui('Нет включённых правил с IP-сетями.')
    status = ('<p class="hint">' + _ui("Маршруты профиля из черновика вступят в силу после применения.") + '</p>'
              if profile and not profile["applied"] else '')
    note = ('<p class="hint">' + _ui("Доменные и протокольные правила доступны в редакторе сценария.") + '</p>'
            if profile else '')
    content = (
        _ui('<div class="routes-scroll"><table class="routes-table"><thead><tr><th>Сеть</th>'
            '<th>Сценарий</th><th>Источник</th><th>Маршрут</th></tr></thead><tbody>')
        + (''.join(rows) or f'<tr><td colspan="4">{empty}</td></tr>') + '</tbody></table></div>'
    )
    pagination = route_pagination(page, has_next=len(matches) > PAGE_SIZE, route_view='container', rule=selected, q=query)
    return (
        _ui('<section class="routing-panel"><h2>Маршруты внутри контейнера</h2>')
        + '<div id="route-results">' + route_search(query, filters, container=True)
        + status + alert + content + pagination + note + '</div></section>'
    )


def decode_mrs_networks(path, fmt, destination):
    from geodata_service_files import mrs_command

    subprocess.run(mrs_command(131072, 'ipcidr', fmt, str(path), str(destination)),
                   capture_output=True, check=True, timeout=15,
                   env={**os.environ, 'GOGC': '35', 'GOMEMLIMIT': '80MiB'})


def service_networks(item):
    if item.get('conditions'):
        return
    yield from item.get('networks', [])
    from geodata_service_files import provider_file
    from service_routes_panel import MRS_DOMAIN_CACHE_LOCK
    for provider in item.get('geo_sets', []):
        path, behavior, fmt = provider_file(provider)
        if behavior != 'ipcidr': continue
        cache = path.with_suffix('.networks')
        with MRS_DOMAIN_CACHE_LOCK:
            if not cache.exists() or cache.stat().st_mtime_ns < path.stat().st_mtime_ns:
                with tempfile.TemporaryDirectory(prefix='.net-cache-', dir=path.parent) as tmp:
                    dest = os.path.join(tmp, 'networks.txt')
                    decode_mrs_networks(path, fmt, dest)
                    os.replace(dest, cache)
        with cache.open(encoding='utf-8') as source:
            for line in source:
                line=line.strip()
                if line and not line.startswith('#'): yield line


def render_table(params):
    container = params.get('route_view') == ['container']
    body = render_container(params) if container else render_routeros(params)
    head = _ui('<!doctype html><html lang="ru"><head><meta charset="utf-8">'
               '<meta name="viewport" content="width=device-width,initial-scale=1"><title>Маршруты</title>')
    return head + '<style>' + ROUTE_STYLES + '</style></head><body>' + route_tabs(container) + body + '</body></html>'


def render_routeros(params):
    import router_routes as rr
    from client_policy import TABLE as CLIENT_TABLE, TAG as CLIENT_TAG
    from quick_scenarios import scenario_owner
    from routing_panel import read_settings
    from service_network_policy import draft_rules, export_selected
    from transit_mode import capture_mode
    settings=read_settings()
    e=lambda x:html.escape(str(x),quote=True)
    query=params.get('q',[''])[0].strip().lower()
    source_filter=params.get('source',['all'])[0]
    status_filter=params.get('status',['all'])[0]
    page=route_page(params)
    try: data=rr.snapshot();error=''
    except Exception as ex: data={'routes':[],'live':False,'observed':''};error=str(ex)
    try: choices=rr.target_choices()
    except Exception: choices=['DIRECT','LOADBALANCE']
    targets=rr.read_targets();fallback=rr.default_target()
    from vpn_balancers import route_labels
    balancer_labels = route_labels()
    def options(selected):
        return ''.join('<option value="'+e(route)+'"'+(' selected' if route==selected else '')+'>'+e(balancer_labels.get(route, route_label(route)))+'</option>' for route in dict.fromkeys(choices+[selected]))
    disabled='' if data['live'] else ' disabled'
    records={r['dst-address']:{'net':r['dst-address'],'router':r,'source':'local','name':r.get('comment','').replace(rr.PREFIX,''),'owner':None} for r in data['routes']}
    for record in records.values():
        if record['router'].get('comment') == rr.SERVICE_ROUTE:
            record.update(source='service', name=_ui('Сеть из правила'))
        elif record['router'].get('comment') == CLIENT_TAG:
            record.update(source='protected', name=_ui('Маршрут перехвата трафика'))
    capture_route = next((route for route in data['routes'] if route.get('dst-address') == '0.0.0.0/0'
                          and route.get('comment') == CLIENT_TAG and route.get('routing-table') == CLIENT_TABLE), None)
    if capture_route:
        record = {'net': '0.0.0.0/0', 'router': capture_route, 'owner': None,
                  'source': 'protected', 'name': _ui('Маршрут перехвата трафика')}
        try:
            if link := applied_capture_link():
                record.update(scenario=link, name=_ui('Маршрут по умолчанию'))
        except (OSError, ValueError) as exc:
            error = (error + ' ' + str(exc)).strip()
        records['0.0.0.0/0'] = record
    owner_index={}
    direct_records = {}
    try:
        capture = capture_mode(check_networks=False)
        for index,item in enumerate(draft_rules()):
            direct = item.get('target') == 'DIRECT'
            if (not item.get('enabled', True) or item.get('port_matches')
                    or (not direct and not export_selected(item, capture))):
                continue
            for raw in service_networks(item):
                net=ipaddress.ip_network(raw,strict=False)
                if net.version!=4:continue
                key=str(net)
                if direct:
                    direct_records.setdefault(key, {'net': key, 'source': 'service', 'name': item['name'],
                                                    'owner': item, 'router': None, 'direct': True})
                    continue
                record=records.setdefault(key,{'net':key,'router':None,'source':'service','name':item['name'],'owner':item})
                if record['router'] is None or record['router'].get('comment')==rr.SERVICE_ROUTE:
                    record.update(source='service',name=item['name'],owner=record['owner'] or item,planned=True)
                owner_index.setdefault((net.prefixlen,int(net.network_address)),(index,item))
    except Exception as ex:error=(error+' '+str(ex)).strip()
    search_net=route_query(query)
    found=[]
    display_records=[*records.values(), *direct_records.values()]
    for net,value in targets.items():
        if value.get('override'):
            display_records.append({'net':net,'router':None,'source':'local','owner':None,'name':value.get('label',_ui('Ручной маршрут')),'manual':value})
    for record in display_records:
        net=ipaddress.ip_network(record['net'])
        route=record['router']
        if net==rr.FAKE:record.update(source='protected',name=_ui('Fake IP · защищён'),owner=None)
        elif record['source']=='service' and not record.get('direct'):
            candidates=[owner_index[(prefix,int(net.network_address) & ((0xffffffff << (32-prefix)) & 0xffffffff))]
                        for prefix in range(net.prefixlen+1)
                        if (prefix,int(net.network_address) & ((0xffffffff << (32-prefix)) & 0xffffffff)) in owner_index]
            if candidates:
                record['owner']=min(candidates,key=lambda x:x[0])[1];record['name']=record['owner']['name']
        owner=record['owner']
        manual=record.get('manual') or (targets.get(record['net']) if record['source']=='local' else None)
        record['manual']=manual
        enabled=manual.get('enabled',True) if manual else owner.get('enabled',True) if owner else not rr.yes(route.get('disabled',False)) if route else False
        record['enabled']=enabled
        if source_filter!='all' and record['source']!=source_filter:continue
        if status_filter!='all' and (status_filter=='enabled')!=enabled:continue
        matches = (search_net.version==4 and net.overlaps(search_net)) if search_net is not None else (query in record['net'].lower() or query in record['name'].lower())
        if query and not matches:continue
        found.append(record)
    found.sort(key=lambda r:((r.get('manual') or {}).get('metric',100),-ipaddress.ip_network(r['net']).prefixlen,int(ipaddress.ip_network(r['net']).network_address)))
    count=len(found);pages=max(1,(count+PAGE_SIZE-1)//PAGE_SIZE);page=min(page,pages)
    rows=[]
    for record in found[(page-1)*PAGE_SIZE:page*PAGE_SIZE]:
        net=record['net'];route=record['router'];owner=record['owner'];name=e(record['name'])
        action='';control='—'
        editable = record['source'] != 'protected' and (record.get('manual') or (route and rr.mutable(route)))
        scenario=record.get('scenario', '—')
        if owner:
            key=scenario_owner(owner)
            scenario=scenario_link(settings, key)
            name=rule_link(owner, owner['name'], key)
            control=rule_link(owner, route_label(owner['target']), key)
            action=_ui('Управляется правилом')
        elif editable:
            value=record.get('manual') or {'target':fallback,'metric':100}
            control=e(balancer_labels.get(value['target'], route_label(value['target'])))
        elif record['source']=='protected':
            action=_ui('Защищён')
            if route is capture_route and capture_route is not None:
                control = e(_ui('Через контейнер'))
        status=_ui('Активен') if record['enabled'] and route and rr.yes(route.get('active')) else _ui('Ожидает применения') if record['enabled'] and not route else _ui('Неактивен') if record['enabled'] else _ui('Отключён')
        override = targets.get(net, {})
        if not error and route and route.get('comment') == rr.SERVICE_ROUTE and not record.get('planned') and not (override.get('override') and override.get('enabled', True)):
            status = _ui('Ожидает удаления')
        metric='100' if owner else '—'
        if editable:
            metric=str((record.get('manual') or {}).get('metric',100))
        if record.get('manual') and record['manual'].get('override'):
            status=_ui('Активен') if record['enabled'] else _ui('Отключён')
        if record.get('direct') or (record.get('manual') or {}).get('target') == 'DIRECT':
            status = _ui('Политика DIRECT') if record['enabled'] else _ui('Отключён')
        row_attr=(' data-manual-net="'+e(net)+'"') if editable else ''
        rows.append(f'<tr{row_attr}><td>{e(net)}</td><td>{scenario}</td><td>{name}</td><td>{control}</td>'
                    f'<td data-route-metric>{metric}</td><td data-route-state>{status}</td><td>{action}</td></tr>')
    def pick(name,values,current):
        return '<select name="'+name+'">'+''.join('<option value="'+value+'"'+(' selected' if value==current else '')+'>'+label+'</option>' for value,label in values)+'</select>'
    filters=pick('source',[('all',_ui('Все источники')),('local',_ui('Локальные')),('service',_ui('Правила')),('protected',_ui('Защищённые'))],source_filter)+pick('status',[('all',_ui('Все статусы')),('enabled',_ui('Включённые')),('disabled',_ui('Отключённые'))],status_filter)
    pagination = route_pagination(page, has_next=page < pages, total=pages, q=query, source=source_filter, status=status_filter)
    state=_ui('Данные RouterOS · шлюз 172.31.41.2') if data['live'] else _ui('Снимок маршрутов. Нет подключения к RouterOS.')
    from route_draft_ui import render as render_draft
    draft_toolbar,draft_script=render_draft(data['routes'],choices,params)
    refresh_script = _ui("""<script>
window.refreshRouteRows=async function(_context,job){
 const response=await fetch(location.href,{cache:'no-store'});
 if(!response.ok)throw Error('Не удалось обновить таблицу маршрутов');
 const doc=new DOMParser().parseFromString(await response.text(),'text/html');
 const fresh=doc.getElementById('route-results');
 if(!fresh)throw Error('Таблица маршрутов не найдена');
 document.getElementById('route-results').replaceWith(document.importNode(fresh,true));
 const done=job.status==='done';
 window.routeDraftRefresh(JSON.parse(doc.getElementById('route-draft-data').textContent),done);
 const status=done?'Изменения применены.':'Ошибка: '+job.message;
 if(!done)window.routeDraftError(status);
 document.getElementById('route-inline-status').textContent=status;
};
</script>""")
    return _ui('<section class="routing-panel"><h2>Маршруты RouterOS</h2><p>')+e(state)+'</p>'+'<p role="alert">'+e(_ui_message(error))+_ui('</p><details><summary>Добавить маршрут</summary><form class="route-add-form" inert><input name="destination" required placeholder="IPv4-сеть/маска" aria-label="IPv4-сеть"><input name="label" maxlength="80" placeholder="Название" aria-label="Название маршрута"><input type="number" name="metric" value="100" min="1" max="254" aria-label="Метрика нового маршрута"><select name="target" aria-label="Маршрут новой сети">')+options(fallback)+'</select><button'+disabled+_ui('>Добавить</button></form><p id="route-inline-status" role="status"></p></details>')+draft_toolbar+route_search(query, filters)+_ui('<div id="route-results"><p>Найдено: ')+str(count)+_ui('</p><div class="routes-scroll"><table class="routes-table"><thead><tr><th>Сеть</th><th>Сценарий</th><th>Источник / название</th><th>Маршрут</th><th>Метрика</th><th>Состояние</th><th>Действия</th></tr></thead><tbody>')+(''.join(rows) or _ui('<tr><td colspan="7">Нет маршрутов по заданному запросу</td></tr>'))+_ui('</tbody></table></div>')+pagination+_ui('</div><p class="hint">Метрика правил — 100. Меньшая метрика имеет приоритет, при равенстве — более узкая сеть. Сети правил редактируются в соответствующем правиле. Локальные и служебные сети, VPN-серверы и DNS защищены. Маршрут Fake IP удалить нельзя.</p></section>')+refresh_script+draft_script
