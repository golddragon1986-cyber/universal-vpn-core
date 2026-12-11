"""Edit a managed VPN connection and its client in one transaction."""
import copy
import hashlib
import html
import json
import math
from pathlib import Path

from ui_i18n import text as _ui
from vpn_connection_overrides import remaining_conflicts, same_connection


def dialog_id(name):
    return 'vpn-editor-' + hashlib.sha256(name.encode()).hexdigest()[:16]


def schema_script():
    from vpn_editor_schema import schemas

    schema = schemas()
    for groups in schema.values():
        for group in groups:
            group['label'] = _ui(group['label'])
            for field in group['fields']:
                field['label'] = _ui(field['label'])
                if 'placeholder' in field:
                    field['placeholder'] = _ui(field['placeholder'])
                if 'options' in field:
                    field['options'] = [[value, _ui(label), *rest] for value, label, *rest in field['options']]
    content = json.dumps(schema, ensure_ascii=False, separators=(',', ':')).replace('<', '\\u003c')
    return '<script id="vpn-editor-schema" type="application/json">' + content + '</script>'


def assets():
    return schema_script() + _ui(Path(__file__).with_name('vpn_editor_ui.html').read_text(encoding='utf-8')) + _ui('''<style>
body .proxy-manager .proxy-manager-table{table-layout:fixed;width:100%}
body .proxy-manager .proxy-manager-table :is(th,td){padding:6px 5px;overflow:hidden}
body .proxy-manager .proxy-manager-table .vpn-country{text-align:center!important;width:5%;white-space:nowrap}
body .proxy-manager .proxy-manager-table .vpn-country img{display:block;width:24px;height:18px;object-fit:cover;margin:auto;border:1px solid #526078;border-radius:2px}
body .proxy-manager .proxy-manager-table .vpn-name-cell{overflow:hidden}
body .proxy-manager .proxy-manager-table .vpn-type{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
body .proxy-manager .vpn-open-editor{display:block;width:100%;padding:0;border:0;background:transparent;color:inherit;text-align:left;font-weight:700;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;cursor:pointer}
body .proxy-manager .vpn-open-editor:hover{text-decoration:underline;color:var(--ui-primary)}
body .proxy-manager .vpn-name-cell small{display:block;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
body .proxy-manager .vpn-endpoint{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
body .proxy-manager .proxy-manager-table .vpn-status-button,body .proxy-manager .proxy-manager-table .proxy-health-btn{width:100%!important;min-width:0!important;margin:0;padding:7px 5px;min-height:38px;box-sizing:border-box;white-space:nowrap!important;line-height:20px}
body .proxy-manager .proxy-manager-table .vpn-traffic{font-size:14px;white-space:nowrap}
body .proxy-manager .proxy-select-cell input[type=checkbox]{display:block;margin:0 auto}
body .proxy-manager .proxy-manager-table tr:not(.vpn-group-heading)>:is(td,th){white-space:nowrap}
body .vpn-editor{width:min(760px,calc(100vw - 36px));max-height:calc(100vh - 40px);overflow:auto;box-sizing:border-box;padding:22px;background:var(--ui-surface,#171e2b);color:var(--ui-text,#f4f7ff);border:1px solid var(--ui-border,#344056);border-radius:12px}
body .vpn-editor::backdrop{background:rgba(0,0,0,.7)}
body .vpn-editor h2{margin:0 0 8px}
body .vpn-editor-name{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
body .vpn-editor-fields{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:10px}
body .vpn-editor-fields label,body .vpn-editor-json{display:grid;gap:4px;min-width:0}
body .vpn-editor :is(input,select,textarea){width:100%;min-width:0;box-sizing:border-box;margin:0}
body .vpn-editor-json textarea{min-height:280px;font-family:monospace}
body .vpn-editor-buttons{display:flex;flex-wrap:wrap;justify-content:flex-end;gap:8px;margin-top:18px}
body .vpn-editor-provider{margin-top:12px}
body .vpn-editor-provider pre{max-height:220px;overflow:auto;white-space:pre-wrap;overflow-wrap:anywhere}
</style><script>
document.addEventListener('click',event=>{
 const open=event.target.closest('[data-vpn-editor]');
 if(open){document.getElementById(open.dataset.vpnEditor)?.showModal();return;}
 const close=event.target.closest('[data-close-editor]');
 if(close)document.getElementById(close.dataset.closeEditor)?.close();
});
(()=>{
function refreshVpnFlags(){
 const cells=[...document.querySelectorAll('.vpn-country[data-vpn-host]')];
 function paintFlag(cell,code){
  const icon=document.createElement('img');
  icon.alt=code;icon.width=24;icon.height=18;icon.loading='lazy';
  icon.onerror=()=>cell.replaceChildren(code);
  icon.src='/assets/vpn-flags/'+code.toLowerCase()+'.png';
  cell.replaceChildren(icon);
 }
 for(const cell of document.querySelectorAll('[data-vpn-flag]')){
  const code=cell.dataset.vpnFlag;
  if(/^[A-Z]{2}$/.test(code))paintFlag(cell,code);
 }
 let tries=0;
 async function countries(){
  if(!cells[0]?.isConnected)return;
  try{const response=await fetch('/api/vpn-countries',{cache:'no-store'});if(!response.ok)return;
   const data=await response.json();let missing=0;
   for(const cell of cells){const code=data.countries?.[cell.dataset.vpnHost];
    if(/^[A-Z]{2}$/.test(code||'')){
     if(cell.dataset.vpnCode!==code){paintFlag(cell,code);cell.dataset.vpnCode=code;}
     cell.title=code;
    }
    else missing++;}
   if(missing&&++tries<8)setTimeout(countries,3000);
  }catch(error){}
 }
 if(cells.length)countries();
}
document.addEventListener('DOMContentLoaded',refreshVpnFlags);
document.addEventListener('vpn-rows-updated',refreshVpnFlags);
})();
</script>''')


def editor_profile(node):
    import vpn_clients

    profile = vpn_clients.canonical(node)
    if node.get('tls_fingerprint') and profile.get('tls') and 'xray_outbound' not in profile:
        profile = {**profile, 'client-fingerprint': node['tls_fingerprint']}
    return profile


def revision(profile, engine, provider=None):
    snapshot = json.dumps([profile, engine, provider], sort_keys=True, ensure_ascii=False, separators=(',', ':'))
    return hashlib.sha256(snapshot.encode()).hexdigest()


def render(node):
    import vpn_clients

    profile = editor_profile(node)
    name = node['proxy']['name']
    engine = vpn_clients.current(node)
    ident = dialog_id(name)
    e = lambda value: html.escape(str(value), quote=True)

    def label(value):
        return e(_ui(value))

    options = []
    for key, title in vpn_clients.NAMES.items():
        installed = vpn_clients.binary(key)
        selected = ' selected' if key == engine else ''
        disabled = ' disabled' if not installed else ''
        suffix = label(' · не установлен') if not installed else ''
        options.append(f'<option value="{e(key)}"{selected}{disabled}>{e(title)}{suffix}</option>')

    messages = {
        'json-syntax': 'Некорректный JSON соединения',
        'json-object': 'Конфигурация соединения должна быть объектом JSON',
        'json-name': 'Имя соединения в JSON должно совпадать с исходным',
        'json-line': 'Строка',
        'json-precision': 'Числа с высокой точностью редактируются во вкладке JSON.',
        'field-error': 'Проверьте значение поля',
        'show-secret': 'Показать секрет',
        'hide-secret': 'Скрыть секрет',
        'editor-default': 'По умолчанию',
        'editor-current': 'Текущее значение',
        'editor-yes': 'Да',
        'editor-no': 'Нет',
    }
    attributes = ''.join(f' data-{key}="{label(message)}"' for key, message in messages.items())
    title_id = f'{ident}-title'
    fields_tab, json_tab = f'{ident}-tab-fields', f'{ident}-tab-json'
    fields_panel, json_panel = f'{ident}-panel-fields', f'{ident}-panel-json'
    raw_profile = e(json.dumps(profile, ensure_ascii=False, indent=2))
    select = ''.join(options)
    provider = node.get('connection_provider')
    conflicts = node.get('connection_conflicts', ())
    comparison = ''
    reset = ''
    if node.get('subscription') and isinstance(provider, dict):
        reset = (f'<button type="submit" name="reset_provider" value="1">'
                 f'{label("Вернуть параметры подписки")}</button>')
        if conflicts:
            paths = ''.join(f'<li><code>{e(path)}</code></li>' for path in conflicts)
            provider_json = e(json.dumps(provider, ensure_ascii=False, indent=2))
            comparison = (
                f'<details class="vpn-editor-provider"><summary>{label("Параметры подписки")}</summary>'
                f'<p>{label("У провайдера изменились поля, которые вы редактировали.")}</p>'
                f'<ul>{paths}</ul><pre>{provider_json}</pre></details>'
            )
    return (
        f'<dialog class="vpn-editor" id="{ident}" aria-labelledby="{title_id}"{attributes}>'
        f'<h2 id="{title_id}">{label("Редактировать соединение")}</h2>'
        f'<p class="vpn-editor-name" title="{e(name)}">{e(name)}</p>'
        '<form method="post" action="/action"><input type="hidden" name="action" value="vpn_edit">'
        f'<input type="hidden" name="name" value="{e(name)}">'
        f'<input type="hidden" name="profile_revision" value="{revision(profile, engine, provider)}">'
        '<div class="vpn-editor-fields vpn-editor-client">'
        f'<label><span>{label("Клиент VPN")}</span><select name="client">{select}</select></label></div>'
        f'<div class="vpn-editor-tabs" role="tablist" aria-label="{label("Настройки соединения")}">'
        f'<button type="button" id="{fields_tab}" role="tab" data-editor-tab="fields" '
        f'aria-controls="{fields_panel}" aria-selected="true">{label("Параметры")}</button>'
        f'<button type="button" id="{json_tab}" role="tab" data-editor-tab="json" '
        f'aria-controls="{json_panel}" aria-selected="false" tabindex="-1">JSON</button></div>'
        f'<section id="{fields_panel}" role="tabpanel" data-editor-panel="fields" aria-labelledby="{fields_tab}">'
        '<div class="vpn-editor-fields" data-editor-fields></div>'
        f'<p class="hint" data-editor-empty hidden>{label("Параметры этого подключения редактируются во вкладке JSON.")}</p>'
        '</section>'
        f'<section id="{json_panel}" role="tabpanel" data-editor-panel="json" aria-labelledby="{json_tab}" hidden>'
        f'<label class="vpn-editor-json"><span>{label("Конфигурация соединения JSON")}</span>'
        f'<textarea name="profile" rows="18" spellcheck="false" autocapitalize="off" autocomplete="off">'
        f'{raw_profile}</textarea></label>{comparison}</section>'
        '<p class="vpn-editor-error" data-editor-error role="alert" hidden></p>'
        f'<div class="vpn-editor-buttons">{reset}<button type="submit">{label("Сохранить")}</button>'
        f'<button type="button" data-close-editor="{ident}">{label("Отмена")}</button></div>'
        '</form></dialog>'
    )


def editor_json(source, name):
    def unique_keys(pairs):
        obj = dict(pairs)
        if len(obj) != len(pairs):
            raise ValueError('JSON соединения содержит повторяющиеся ключи')
        return obj

    def finite_values(value):
        raise ValueError('JSON соединения содержит недопустимое число')

    def finite_float(value):
        number = float(value)
        if not math.isfinite(number):
            finite_values(value)
        return number

    try:
        profile = json.loads(source, object_pairs_hook=unique_keys, parse_constant=finite_values,
                             parse_float=finite_float)
    except json.JSONDecodeError as error:
        raise ValueError(f'Некорректный JSON соединения. Строка {error.lineno}, столбец {error.colno}.') from None
    except RecursionError:
        raise ValueError('JSON соединения содержит слишком глубокую вложенность') from None
    if not isinstance(profile, dict):
        raise ValueError('Конфигурация соединения должна быть объектом JSON')
    if profile.get('name') != name:
        raise ValueError('Имя соединения в JSON должно совпадать с исходным')
    if not isinstance(profile.get('type'), str) or not profile['type'].strip():
        raise ValueError('Укажите тип соединения в JSON')
    if 'xray_outbound' in profile and not isinstance(profile['xray_outbound'], dict):
        raise ValueError('Поле xray_outbound должно быть объектом JSON')
    return profile


def update(name, data):
    import proxy_manager as manager
    import vpn_clients as clients

    def value(key):
        return data.get(key, [''])[0].strip()

    with clients.LOCK:
        old = manager.read()
        changed = copy.deepcopy(old)
        node = next((item for item in changed['nodes'] if item['proxy']['name'] == name), None)
        if node is None:
            raise ValueError('Соединение не найдено')
        if node.get('provider_profile_key'):
            raise ValueError('Параметры профиля меняются при обновлении подписки.')
        previous_engine = clients.current(node)
        previous_profile = editor_profile(node)
        provider = node.get('connection_provider')
        expected = value('profile_revision')
        if expected and expected != revision(previous_profile, previous_engine, provider):
            raise ValueError('Соединение изменилось после открытия редактора. Откройте его снова.')

        reset = value('reset_provider') == '1'
        engine = previous_engine if reset else value('client')
        if engine not in clients.NAMES:
            raise ValueError('Неизвестный VPN-клиент')
        if not clients.binary(engine):
            raise ValueError('Сначала установите ' + clients.NAMES[engine] + ' во вкладке «Компоненты»')
        if reset:
            if not node.get('subscription') or not isinstance(provider, dict):
                raise ValueError('Сохранённые параметры подписки отсутствуют')
            profile = copy.deepcopy(provider)
        else:
            profile = editor_json(value('profile'), name)

        if node.get('subscription'):
            provider = provider if isinstance(provider, dict) else clients.canonical(node)
            if same_connection(profile, provider):
                node.pop('connection_provider', None)
                node.pop('connection_conflicts', None)
            else:
                node['connection_provider'] = provider
                if conflicts := node.get('connection_conflicts'):
                    unresolved = remaining_conflicts(conflicts, provider, profile)
                    if unresolved:
                        node['connection_conflicts'] = unresolved
                    else:
                        node.pop('connection_conflicts', None)
        node['connection'] = profile
        node['client'] = engine
        node.pop('tls_fingerprint', None)
        if previous_engine == 'sing-box' and 'sing-box' not in node.setdefault('client_proxies', {}):
            node['client_proxies']['sing-box'] = copy.deepcopy(node['proxy'])
        previous_file = None
        path = None
        if engine == 'mihomo':
            node['proxy'] = clients.convert(clients.effective_profile(node), engine)
            clients.validate(engine, {'proxies': [node['proxy']], 'rules': ['MATCH,DIRECT']})
        else:
            path, cfg, port = clients.build_external(node, engine)
            clients.validate(engine, cfg)
            previous_file = path.read_bytes() if path.exists() else None
            node.setdefault('client_ports', {})[engine] = port
            node['proxy'] = {'name': name, 'type': 'socks5', 'server': '127.0.0.1',
                             'port': port, 'udp': profile.get('udp', True)}
            node.setdefault('client_proxies', {})[engine] = copy.deepcopy(node['proxy'])
        try:
            if path:
                clients.write(path, json.dumps(cfg).encode(), 0o600)
                if engine != 'sing-box' or not clients.reload_sb():
                    clients.ensure_runtime(engine, force=True)
            manager.save(changed)
            manager.sync()
            if previous_engine != engine and previous_engine in ('sing-box', 'xray'):
                clients.remove_unused([name], only=previous_engine)
        except Exception:
            manager.save(old)
            if path:
                if previous_file is None: path.unlink(missing_ok=True)
                else: clients.write(path, previous_file, 0o600)
                try:
                    if engine != 'sing-box' or not clients.reload_sb():
                        clients.ensure_runtime(engine, force=True)
                except Exception: pass
            manager.sync()
            raise ValueError('Не удалось применить соединение; предыдущая конфигурация восстановлена') from None
        if previous_engine != engine:
            for unused in ('sing-box', 'xray'):
                if not clients.users(unused):
                    try: clients.pause_unused(unused)
                    except Exception: pass
        return 'Соединение «' + name + '» обновлено'
