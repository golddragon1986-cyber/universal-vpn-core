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
.routes-table form{margin:0}
.routes-table select{max-width:240px;min-width:160px;margin:0}
.route-row-actions{display:flex;gap:6px}
.routes-table input[name=metric]{width:70px;height:40px;box-sizing:border-box;margin:0}
.routes-table .route-condition{min-width:170px;max-width:440px;overflow-wrap:anywhere}
.routes-table .route-rule-source{display:block;color:var(--ui-muted);margin-block-start:4px}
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


def profile_container_hint(settings):
    from router_routes import profile_match_routes

    try:
        profile = profile_match_routes(settings)
    except (OSError, ValueError):
        return ''
    if not profile:
        return ''
    return ('<p class="hint">' + _ui('Маршруты профиля проверяются внутри контейнера.') + ' '
            + f'<a href="{route_url(route_view="container")}">{_ui("Внутри контейнера")}</a></p>')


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


def container_networks(items, exported, query, errors):
    """Stream distinct IPv4 network matches in rule order."""
    search = route_query(query)
    seen = set()
    for item in items:
        name_matches = query in item['name'].lower()
        try:
            for value in service_networks(item):
                net = ipaddress.ip_network(value, strict=False)
                if net.version != 4 or net in seen or str(net) in exported:
                    continue
                if search is not None and (search.version != 4 or not net.overlaps(search)):
                    continue
                if search is None and not name_matches and query not in str(net):
                    continue
                seen.add(net)
                yield net, item
        except (ValueError, OSError, subprocess.SubprocessError) as exc:
            errors.append(str(exc))


def condition_leaves(tree):
    from service_rule_conditions import leaves

    return tuple(leaves(tree)) if tree else ()


def has_network_condition(item):
    return any(leaf["kind"] in {"IP-CIDR", "IP-CIDR6", "SRC-IP-CIDR", "GEOIP", "SRC-GEOIP"}
               for leaf in condition_leaves(item.get("conditions")))


def condition_matches(tree, query, labels):
    if not query:
        return True
    fields = condition_leaves(tree)
    if search := route_query(query):
        for field in fields:
            if field["kind"] not in {"IP-CIDR", "IP-CIDR6", "SRC-IP-CIDR"}:
                continue
            net = route_query(field["value"])
            if net is not None and net.version == search.version and net.overlaps(search):
                return True
        return False
    return any(query in value.casefold() for value in (*labels, *(field["value"] for field in fields)))


def condition_cell(tree):
    from service_routes_panel import render_condition_summary

    return render_condition_summary(tree) or _ui("Условие этого типа отображается в редакторе сценария.")


def geodata_sources(tree):
    files = set()
    for leaf in condition_leaves(tree):
        if leaf["kind"] == "GEOSITE":
            files.add("GeoSite.dat")
        elif leaf["kind"] in {"GEOIP", "SRC-GEOIP"}:
            files.add("GeoIP.dat")
    return f'<small class="route-rule-source">{" · ".join(sorted(files))}</small>' if files else ""


def profile_rule_name(row):
    if row["fallback"]:
        return _ui("Маршрут по умолчанию")
    return f'{_ui("Правило")} {row["position"]}'


def profile_route_row(profile, row):
    from vpn_provider_scenario_ui import editor_url

    url = escape(editor_url(profile["channel"], return_tab="routes"))
    link = f'<a href="{url}" data-scenario-editor aria-haspopup="dialog">'
    tree = row.get("conditions")
    condition = _ui("Маршрут по умолчанию") if row["fallback"] else condition_cell(tree)
    rule = '—' if row["fallback"] else link + escape(profile_rule_name(row)) + '</a>' + geodata_sources(tree)
    return (f'<tr><td class="route-condition">{condition}</td><td>{link}{escape(profile["name"])}</a></td>'
            f'<td>{rule}</td><td>{escape(row["target_label"])}</td></tr>')


def render_container(params):
    import router_routes as rr
    from quick_report import service_destinations
    from quick_scenarios import scenario_owner
    from routing_panel import read_settings
    from service_network_policy import draft_rules, has_networks
    from service_rule_conditions import available

    settings = read_settings()
    rules = {}
    errors = []
    for item in draft_rules():
        try:
            if not item.get('enabled', True) or item.get('target') == 'PASS':
                continue
            if tree := item.get('conditions'):
                display = has_network_condition(item) and available(tree)
            else:
                display = item.get('target') != 'DIRECT' and has_networks(item)
            if display:
                rules[item.get('id') or 'name:' + item['name']] = item
        except (ValueError, OSError) as exc:
            errors.append(str(exc))
    try:
        profile = rr.profile_match_routes(settings)
    except (ValueError, OSError) as exc:
        profile = None
        errors.append(str(exc))
    profile_rows = {
        f'profile:{profile["channel"]}:{row["position"]}': row for row in profile["rows"]
    } if profile else {}
    selected = params.get('rule', [''])[0]
    if selected not in rules and selected not in profile_rows:
        selected = ''
    query = params.get('q', [''])[0].strip().casefold()
    page = route_page(params)
    profile_options = ((key, f'{profile["name"]} · {profile_rule_name(row)}') for key, row in profile_rows.items())
    native_options = ((key, item["name"]) for key, item in rules.items())
    options = '<option value="">' + _ui('Все правила') + '</option>'
    options += ''.join(
        f'<option value="{escape(key)}"{" selected" if key == selected else ""}>{escape(name)}</option>'
        for key, name in chain(profile_options, native_options)
    )
    filters = _ui('<select name="rule" aria-label="Правило">') + options + '</select>'
    items = [item for key, item in rules.items() if not selected or key == selected]
    profile_matches = [
        row for key, row in profile_rows.items() if (not selected or key == selected)
        and condition_matches(row.get("conditions"), query, (profile["name"], profile_rule_name(row), row["target_label"]))
    ]
    network_items = [item for item in items if not item.get("conditions")]
    condition_items = [
        item for item in items if item.get("conditions")
        and condition_matches(item["conditions"], query, (item["name"],))
    ]
    native_matches = ()
    if network_items:
        try:
            exported = service_destinations() | {str(rr.FAKE)}
            exported.update(net for net, value in rr.read_targets().items() if value.get('enabled', True))
            native_matches = container_networks(network_items, exported, query, errors)
        except (ValueError, OSError, subprocess.SubprocessError) as exc:
            errors.append(str(exc))
    records = chain(
        (("profile", row) for row in profile_matches if not row["fallback"]),
        native_matches,
        ((None, item) for item in condition_items),
        (("profile", row) for row in profile_matches if row["fallback"]),
    )
    offset = (page - 1) * PAGE_SIZE
    matches = list(islice(records, offset, offset + PAGE_SIZE + 1))
    rows = []
    for net, item in matches[:PAGE_SIZE]:
        if net == "profile":
            rows.append(profile_route_row(profile, item))
            continue
        owner = scenario_owner(item)
        scenario = scenario_link(settings, owner)
        rule = rule_link(item, item['name'], owner)
        target = escape(route_label(item.get('target') or 'SELECTOR'))
        if net is None:
            tree = item["conditions"]
            cell = f'<td class="route-condition">{condition_cell(tree)}</td>'
            rule += geodata_sources(tree)
        else:
            cell = f'<td>{net}</td>'
        rows.append(f'<tr>{cell}<td>{scenario}</td><td>{rule}</td><td>{target}</td></tr>')
    alert = ''.join('<p role="alert">' + escape(_ui_message(error)) + '</p>' for error in dict.fromkeys(errors))
    empty = _ui('Нет маршрутов по заданному запросу') if rules or profile_rows else _ui('Нет включённых правил с IP-сетями.')
    heading = _ui('Сеть / условие') if profile_rows or any(item.get("conditions") for item in rules.values()) else _ui('Сеть')
    status = ('<p class="hint">' + _ui("Маршруты профиля из черновика вступят в силу после применения.") + '</p>'
              if profile and not profile["applied"] else '')
    content = (
        f'<div class="routes-scroll"><table class="routes-table"><thead><tr><th>{heading}</th>'
        + _ui('<th>Сценарий</th><th>Правило</th><th>Маршрут</th></tr></thead><tbody>')
        + (''.join(rows) or f'<tr><td colspan="4">{empty}</td></tr>') + '</tbody></table></div>'
    )
    pagination = route_pagination(page, has_next=len(matches) > PAGE_SIZE, route_view='container', rule=selected, q=query)
    return (
        _ui('<section class="routing-panel"><h2>Маршруты внутри контейнера</h2>')
        + '<div id="route-results">' + route_search(query, filters, container=True)
        + status + alert + content + pagination + '</div></section>'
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
    from client_policy import TAG as CLIENT_TAG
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
        scenario='—'
        if owner:
            key=scenario_owner(owner)
            scenario=scenario_link(settings, key)
            name=rule_link(owner, owner['name'], key)
            control=rule_link(owner, route_label(owner['target']), key)
            action=_ui('Управляется правилом')
        elif record.get('manual') or (route and rr.mutable(route)):
            value=record.get('manual') or {'target':fallback,'metric':100}
            key=('local:'+net) if value.get('override') else route['.id']
            def fields(action):
                return '<input type="hidden" name="action" value="'+action+'"><input type="hidden" name="route_token" value="'+e(rr.TOKEN)+'"><input type="hidden" name="route_id" value="'+e(key)+'">'
            control='<form method="post">'+fields('route_target')+_ui('<select name="target" aria-label="Маршрут сети ')+e(net)+'" onchange="this.form.requestSubmit()"'+disabled+'>'+options(value['target'])+'</select></form>'
            action='<div class="route-row-actions"><form method="post">'+fields('route_toggle')+'<button'+disabled+'>'+(_ui('Отключить') if record['enabled'] else _ui('Включить'))+'</button></form><form method="post">'+fields('route_delete')+'<button class="danger"'+disabled+_ui('>Удалить</button></form></div>')
        elif record['source']=='protected': action=_ui('Защищён')
        status=_ui('Активен') if record['enabled'] and route and rr.yes(route.get('active')) else _ui('Ожидает применения') if record['enabled'] and not route else _ui('Неактивен') if record['enabled'] else _ui('Отключён')
        override = targets.get(net, {})
        if not error and route and route.get('comment') == rr.SERVICE_ROUTE and not record.get('planned') and not (override.get('override') and override.get('enabled', True)):
            status = _ui('Ожидает удаления')
        metric='100' if owner else '—'
        if record.get('manual') or (route and rr.mutable(route)):
            value=record.get('manual') or {'metric':100}
            metric='<form method="post">'+fields('route_metric')+'<input type="number" name="metric" min="1" max="254" value="'+str(value.get('metric',100))+_ui('" aria-label="Метрика сети ')+e(net)+'" onchange="this.form.requestSubmit()"'+disabled+'></form>'
        if record.get('manual') and record['manual'].get('override'):
            status=_ui('Активен') if record['enabled'] else _ui('Отключён')
        if record.get('direct') or (record.get('manual') or {}).get('target') == 'DIRECT':
            status = _ui('Политика DIRECT') if record['enabled'] else _ui('Отключён')
        row_attr=(' data-manual-net="'+e(net)+'"') if record.get('manual') or (route and rr.mutable(route)) else ''
        rows.append(f'<tr{row_attr}><td>{e(net)}</td><td>{scenario}</td><td>{name}</td><td>{control}</td>'
                    f'<td data-route-metric>{metric}</td><td data-route-state>{status}</td><td>{action}</td></tr>')
    def pick(name,values,current):
        return '<select name="'+name+'">'+''.join('<option value="'+value+'"'+(' selected' if value==current else '')+'>'+label+'</option>' for value,label in values)+'</select>'
    filters=pick('source',[('all',_ui('Все источники')),('local',_ui('Локальные')),('service',_ui('Правила')),('protected',_ui('Защищённые'))],source_filter)+pick('status',[('all',_ui('Все статусы')),('enabled',_ui('Включённые')),('disabled',_ui('Отключённые'))],status_filter)
    pagination = route_pagination(page, has_next=page < pages, total=pages, q=query, source=source_filter, status=status_filter)
    state=_ui('Данные RouterOS · шлюз 172.31.41.2') if data['live'] else _ui('Снимок маршрутов. Нет подключения к RouterOS.')
    from route_draft_ui import render as render_draft
    draft_toolbar,draft_script=render_draft(data['routes'],choices,params)
    refresh_script = _ui("<script>window.refreshRouteRows=async function(context,job){\nconst status=document.getElementById('route-inline-status');\nif(job.status==='done'||context.action==='route_apply'){\n const response=await fetch(location.href,{cache:'no-store'});if(!response.ok)throw Error('Не удалось обновить таблицу маршрутов');\n const doc=new DOMParser().parseFromString(await response.text(),'text/html'),fresh=doc.getElementById('route-results');\n if(!fresh)throw Error('Таблица маршрутов не найдена');\n document.getElementById('route-results').replaceWith(document.importNode(fresh,true));\n if(context.action==='route_apply'){window.routeDraftRefresh(JSON.parse(doc.getElementById('route-draft-data').textContent),job.status==='done');if(job.status!=='done')window.routeDraftError('Ошибка: '+job.message);}\n if(context.action==='route_add'&&context.form.isConnected&&new URLSearchParams(new FormData(context.form)).toString()===context.baseline){context.form.elements.destination.value='';context.form.elements.label.value='';delete context.form.dataset.queueDirty;}\n status.textContent=job.status!=='done'?'Ошибка: '+job.message:context.action==='route_apply'?'Изменения применены.':context.action==='route_add'?'Маршрут добавлен.':context.action==='route_delete'?'Маршрут удалён.':'Маршрут изменён.';\n}else status.textContent='Ошибка: '+(job.message||'Маршрут не применён');\n};</script>")
    return _ui('<section class="routing-panel"><h2>Маршруты RouterOS</h2><p>')+e(state)+'</p>'+profile_container_hint(settings)+'<p role="alert">'+e(_ui_message(error))+_ui('</p><details><summary>Добавить маршрут</summary><form method="post" class="route-add-form"><input type="hidden" name="action" value="route_add"><input type="hidden" name="route_token" value="')+e(rr.TOKEN)+_ui('"><input name="destination" required placeholder="IPv4-сеть/маска" aria-label="IPv4-сеть"><input name="label" maxlength="80" placeholder="Название" aria-label="Название маршрута"><input type="number" name="metric" value="100" min="1" max="254" aria-label="Метрика нового маршрута"><select name="target" aria-label="Маршрут новой сети">')+options(fallback)+'</select><button'+disabled+_ui('>Добавить</button></form><p id="route-inline-status" role="status"></p></details>')+draft_toolbar+route_search(query, filters)+_ui('<div id="route-results"><p>Найдено: ')+str(count)+_ui('</p><div class="routes-scroll"><table class="routes-table"><thead><tr><th>Сеть</th><th>Сценарий</th><th>Источник / название</th><th>Маршрут</th><th>Метрика</th><th>Состояние</th><th>Действия</th></tr></thead><tbody>')+(''.join(rows) or _ui('<tr><td colspan="7">Нет маршрутов по заданному запросу</td></tr>'))+_ui('</tbody></table></div>')+pagination+_ui('</div><p class="hint">Метрика правил — 100. Меньшая метрика имеет приоритет, при равенстве — более узкая сеть. Сети правил редактируются в соответствующем правиле. Локальные и служебные сети, VPN-серверы и DNS защищены. Маршрут Fake IP удалить нельзя.</p></section>')+refresh_script+draft_script
