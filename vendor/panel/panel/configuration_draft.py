"""Persistent configuration draft, isolated from runtime/background readers."""
import contextvars
import hashlib
import json
import sqlite3
import threading
import uuid
from contextlib import ExitStack, contextmanager, closing
from pathlib import Path

ROOT = Path('/etc/mihomo')
LOCK = threading.RLock()
VIEW = contextvars.ContextVar('configuration_draft', default=None)
FILES = {'routing-settings.json', 'dns-settings.json', 'service-routes.json',
         'local-domain-dns.json', 'ru-blocked-local-add.txt', 'ru-blocked-local-remove.txt',
         'ru-blocked-local-delete.txt', 'ru-blocked-source.txt', 'ru-blocked-filters.txt', 'scheduler-tasks.json'}
ACTION_NAMES = {'routing_save', 'dns_save', 'scenario_save', 'scenario_create', 'scenario_clone', 'scenario_delete',
                'scenario_dns_save', 'scenario_dns_reset', 'scenario_json_save',
                'scenario_failover_save', 'scenario_failover_json_save', 'scenario_failover_delete',
                'subscription_scenario_save', 'subscription_scenario_json_save',
                'balancer_strategy', 'profile_pool_settings',
                'domain_dns', 'filter_save', 'clear_auto_domains',
                'add', 'enable', 'disable', 'delete', 'route_apply', 'client_apply'}
NEW_SCENARIO_SCOPES = {'service_save': 'owner_scenario', 'scenario_geodata_add': 'scenario', 'scenario_dns_save': 'scenario'}
SCENARIO_SCOPES = {
    **NEW_SCENARIO_SCOPES, 'scenario_save': 'scenario', 'scenario_dns_reset': 'scenario', 'scenario_delete': 'scenario',
    'service_toggle': 'owner_scenario', 'service_delete': 'owner_scenario', 'service_move': 'owner_scenario',
    'scenario_geodata_route': 'scenario', 'scenario_geodata_edit': 'scenario', 'scenario_geodata_remove': 'scenario',
}
SCENARIO_SETTINGS = 'routing-settings.json'
SCENARIO_RULES = 'service-routes.json'
SCENARIO_SAVED = 'Сценарий сохранён.'


def staged_action(action):
    if action in {'service_refresh_geodata', 'service_update_source'}:
        return False
    return action in ACTION_NAMES or action.startswith(('service_', 'route_', 'scenario_geodata_'))


def staging():
    return bool(VIEW.get() and VIEW.get().get('writing'))


def directory():
    return ROOT / 'rules/.configuration-draft'


def load():
    path = directory() / 'manifest.json'
    manifest = json.loads(path.read_bytes()) if path.exists() else {'files': {}, 'revision': 0}
    if manifest.get('scenario_commit'):
        with LOCK:
            manifest = json.loads(path.read_bytes())
            if manifest.get('scenario_commit'):
                finish_scenario_commit(manifest)
    if manifest.get('applying_job'):
        database = ROOT/'rules/configuration-jobs.sqlite3'
        with closing(sqlite3.connect(database)) as db:
            row = db.execute('SELECT status FROM jobs WHERE id=?',(manifest['applying_job'],)).fetchone()
        if row and row[0] == 'done':
            clean_providers(set(manifest.get('obsolete_providers',[])) | set(manifest.get('created_providers',[])))
            manifest = {'files':{}, 'revision':manifest['revision']}
            save(manifest)
        elif row and row[0] == 'failed':
            if previous := manifest.get('rollback_draft'):
                draft = previous['files'].get(SCENARIO_RULES)
                protected = provider_refs(directory() / draft.get('file', SCENARIO_RULES)) if draft else ()
                clean_providers(set(manifest.get('created_providers', [])) - set(previous.get('created_providers', [])),
                                protected)
                manifest = {**previous, 'revision': manifest['revision']}
                save(manifest)
            elif manifest.get('discard_on_failure'):
                clean_providers(manifest.get('created_providers', []), provider_refs(ROOT/'rules/service-routes.json'))
                manifest = {'files': {}, 'revision': manifest['revision']}
                save(manifest)
            else:
                manifest.pop('applying_job', None)
                from durable_io import write
                write(path, json.dumps(manifest, ensure_ascii=False).encode())
    return manifest


def active_bytes(name):
    path = ROOT / 'rules' / name
    return path.read_bytes() if path.exists() else None


def digest(raw):
    return hashlib.sha256(raw).hexdigest() if raw is not None else None


def equivalent(name, a, b):
    if a == b: return True
    try:
        if name.endswith('.json'):
            a, b = json.loads(a or b'{}'), json.loads(b or b'{}')
            if name == 'dns-settings.json':
                for value in (a, b):
                    for row in value.get('servers', []): row.pop('id', None)
            return a == b
        return set((a or b'').splitlines()) == set((b or b'').splitlines())
    except (ValueError, TypeError): return False


def state_path(path):
    path = Path(path); view = VIEW.get()
    if view and path.parent == ROOT / 'rules' and path.name in view['files']:
        return directory() / view['files'][path.name].get('file', path.name)
    return path


def capture_write(path, raw):
    path = Path(path); view = VIEW.get()
    if not staging() or path.parent != ROOT / 'rules' or path.name not in FILES: return False
    name = path.name
    original = active_bytes(name)
    if equivalent(name, original, raw):
        view['files'].pop(name, None)
        return True
    entry = dict(view['files'].get(name, {'baseline': digest(original)}))
    entry['file'] = write_shadow(raw)
    view['files'][name] = entry
    return True


def write_shadow(raw):
    from durable_io import write

    name = 'data-' + uuid.uuid4().hex
    token = VIEW.set(None)
    try:
        directory().mkdir(mode=0o700, exist_ok=True)
        write(directory() / name, raw)
    finally: VIEW.reset(token)
    return name


@contextmanager
def preview():
    with LOCK:
        token = VIEW.set(load())
        try: yield
        finally: VIEW.reset(token)


@contextmanager
def applied():
    """Read the applied configuration even while rendering a draft preview."""
    with LOCK:
        token = VIEW.set(None)
        try:
            yield
        finally:
            VIEW.reset(token)


def save(manifest):
    from durable_io import write
    manifest.pop('writing', None)
    manifest['revision'] += 1
    directory().mkdir(mode=0o700, exist_ok=True)
    write(directory() / 'manifest.json', json.dumps(manifest, ensure_ascii=False).encode())
    clean_shadows(manifest)


def clean_shadows(manifest):
    root = directory()
    if not root.is_dir():
        return
    keep = {entry.get('file', name) for name, entry in manifest['files'].items()}
    keep.update(manifest.get('scenario_commit', {}).values())
    keep.update(entry.get('file', name)
                for name, entry in manifest.get('rollback_draft', {}).get('files', {}).items())
    for path in root.iterdir():
        if path.name not in keep and (path.name.startswith('data-') or path.name in FILES):
            path.unlink(missing_ok=True)


def provider_refs(path):
    if not path.exists(): return set()
    return {name for item in json.loads(path.read_bytes()) for name in item.get('geo_sets', [])}


def defer_provider_removal(names):
    if not staging(): return False
    view = VIEW.get()
    view['obsolete_providers'] = sorted(set(view.get('obsolete_providers', [])) | set(names))
    return True


def clean_providers(names, protected=()):
    from geodata_service_files import remove_providers
    remove_providers(set(names) - set(protected) - provider_refs(ROOT/'rules/service-routes.json'))


def status():
    with LOCK:
        manifest = load()
        sections = list(manifest['files'])
        sections.extend(key for key in ('routes', 'clients') if manifest.get(key))
        changes = manifest.get('scenario_changes', {})
        if changes.get('provider'):
            sections.append('provider-scenarios')
        if changes.get('balancers') or changes.get('profile_pools'):
            sections.append('balancers')
        return {'pending': bool(sections), 'revision': manifest['revision'], 'sections': sections}


def stage_scenario_creation(action, data):
    from routing_panel import read_settings
    from scenario_panel import create_profile

    fields = data if action == 'scenario_create' else {
        field: data['new_scenario_' + field] for field in ('name', 'fallback') if 'new_scenario_' + field in data
    }
    return create_profile(fields, read_settings())


def finish_scenario_commit(manifest):
    """Finish an interrupted or newly recorded save of inactive scenario data."""
    from durable_io import write

    for name, shadow in manifest['scenario_commit'].items():
        write(ROOT / 'rules' / name, (directory() / shadow).read_bytes())
    draft = manifest['files'].get(SCENARIO_RULES)
    active_refs = provider_refs(ROOT / 'rules' / SCENARIO_RULES)
    draft_refs = provider_refs(directory() / draft.get('file', SCENARIO_RULES)) if draft else active_refs
    obsolete = set(manifest.get('obsolete_providers', []))
    clean_providers(obsolete, draft_refs)
    manifest['obsolete_providers'] = sorted(obsolete & (active_refs | draft_refs))
    manifest['created_providers'] = sorted(set(manifest.get('created_providers', [])) - active_refs)
    manifest.pop('scenario_commit')
    write(directory() / 'manifest.json', json.dumps(manifest, ensure_ascii=False).encode())
    clean_shadows(manifest)


def prepare_inactive_scenario_commit(manifest, key, *, deleting=False):
    return prepare_inactive_scenarios_commit(manifest, (key,), deleting=deleting)


def prepare_inactive_scenarios_commit(manifest, keys, *, deleting=False):
    """Move only the indicated inactive user scenarios out of the shared draft."""
    from quick_scenarios import USER_SCENARIO, scenario_owner
    from routing_panel import normalize_settings

    identifiers = {key: USER_SCENARIO.fullmatch(key) for key in keys}
    if not identifiers or not all(identifiers.values()) or set(identifiers).intersection(manifest.get('scenario_json_keys', ())):
        return False
    files = manifest['files']
    names = (SCENARIO_SETTINGS, SCENARIO_RULES) if SCENARIO_RULES in files else (SCENARIO_SETTINGS,)
    active = {name: active_bytes(name) for name in names}
    staged = {name: (directory() / files[name].get('file', name)).read_bytes() if name in files else raw
              for name, raw in active.items()}
    current, edited = (json.loads(raw or b'{}') for raw in (active[SCENARIO_SETTINGS], staged[SCENARIO_SETTINGS]))
    if any(key in identifiers for key in (current.get('quick_scenario'), edited.get('quick_scenario'))):
        return False
    edited_profiles = edited.get('scenario_profiles')
    if not deleting and (not isinstance(edited_profiles, dict) or
                         any(edited_profiles.get(key) is None for key in identifiers)):
        return False
    updates = {}
    active_profiles = current.get('scenario_profiles')
    active_profiles = active_profiles if isinstance(active_profiles, dict) else {}
    for key, identifier in identifiers.items():
        if deleting:
            saved_number = normalize_settings(current).get('scenario_id_high_water', 0)
            if key in active_profiles or saved_number < int(identifier[1]):
                active_profiles.pop(key, None)
                if not active_profiles:
                    current.pop('scenario_profiles', None)
                current['scenario_id_high_water'] = max(saved_number, int(identifier[1]))
                updates[SCENARIO_SETTINGS] = current
        elif active_profiles.get(key) != edited_profiles[key]:
            active_profiles[key] = edited_profiles[key]
            current['scenario_profiles'] = active_profiles
            updates[SCENARIO_SETTINGS] = current

    old_rules, draft_rules = (json.loads(raw or b'[]') for raw in (active.get(SCENARIO_RULES), staged.get(SCENARIO_RULES)))
    old_owned = [row for row in old_rules if scenario_owner(row) in identifiers]
    new_owned = [row for row in draft_rules if scenario_owner(row) in identifiers]
    if old_owned != new_owned:
        others = [row for row in old_rules if scenario_owner(row) not in identifiers]
        if others == [row for row in draft_rules if scenario_owner(row) not in identifiers]:
            updates[SCENARIO_RULES] = draft_rules
        else:
            position = next((index for index, row in enumerate(old_rules) if scenario_owner(row) in identifiers), len(others))
            updates[SCENARIO_RULES] = others[:position] + new_owned + others[position:]
    if not updates:
        return False

    writes = {}
    for name, value in updates.items():
        if name in files and files[name]['baseline'] != digest(active[name]):
            raise ValueError('Действующая конфигурация изменилась: ' + name + '. Отмените черновик и повторите изменения.')
        raw = json.dumps(value, ensure_ascii=False, indent=2).encode()
        if equivalent(name, raw, staged[name]):
            writes[name] = files.pop(name).get('file', name)
        elif name == SCENARIO_SETTINGS and normalize_settings(value) == normalize_settings(edited):
            writes[name] = write_shadow(raw)
            files.pop(name)
        else:
            writes[name] = write_shadow(raw)
            files[name]['baseline'] = digest(raw)
    manifest['scenario_commit'] = writes
    return True


def prepare_failover_changes(previous, create, prepare_commit=None):
    manifest = {**previous, 'files': {name: dict(entry) for name, entry in previous['files'].items()}, 'writing': True}
    rules = ROOT / 'rules' / SCENARIO_RULES
    entry = previous['files'].get(SCENARIO_RULES)
    protected = provider_refs(directory() / entry.get('file', SCENARIO_RULES) if entry else rules)
    token = VIEW.set(manifest)
    names = protected
    try:
        result = create()
        names = provider_refs(state_path(rules))
        if prepare_commit:
            prepare_commit(manifest, result)
        created = set(manifest.get('created_providers', [])) | (names - provider_refs(rules))
        manifest['created_providers'] = sorted(created & names)
    except Exception:
        try:
            names = names | provider_refs(state_path(rules))
        finally:
            VIEW.reset(token)
        clean_providers(names - protected, protected)
        clean_shadows(previous)
        raise
    else:
        VIEW.reset(token)
    return manifest, result


def save_failover_group(create, *, deleting=False):
    """Save inactive scenario copies and the scheduler file in one recoverable commit."""
    def prepare_commit(manifest, result):
        primary, reserve, scheduler_raw = result
        if primary or reserve:
            keys = tuple(key for key in (primary, reserve) if key)
            committed = prepare_inactive_scenarios_commit(manifest, keys, deleting=deleting)
            if not deleting and (len(set(keys)) != 2 or not committed):
                raise ValueError('Не удалось сохранить копии сценариев автопереключения.')
        manifest.setdefault('scenario_commit', {})['scheduler-tasks.json'] = write_shadow(scheduler_raw)

    with LOCK:
        previous = load()
        if previous.get('applying_job'):
            raise ValueError('Дождитесь завершения применения конфигурации')
        manifest, (primary, reserve, _) = prepare_failover_changes(previous, create, prepare_commit)
        save(manifest)
        finish_scenario_commit(manifest)
        return primary, reserve


def stage_failover_apply(create, revision, job_id):
    """Stage wizard copies, retaining the original draft until the queue commits."""
    with LOCK:
        previous = load()
        if previous.get('applying_job'):
            raise ValueError('Дождитесь завершения применения конфигурации')
        if revision is not None and int(revision) != previous['revision']:
            raise ValueError('Черновик изменился. Повторите применение.')
        manifest, task = prepare_failover_changes(previous, create)
        manifest.update(applying_job=job_id, rollback_draft=previous)
        save(manifest)
        return task, manifest['revision']


def stage(raw, execute, *, scenario=False):
    from urllib.parse import parse_qs, urlencode
    data = parse_qs(raw); action = data.get('action', [''])[0]
    if not staged_action(action) and not (scenario and action == 'quick_scenario'): raise ValueError('Это действие применяется отдельно')
    with LOCK:
        manifest = load()
        created_scenario = None
        routing_scenario = None
        if manifest.get('applying_job'):raise ValueError('Дождитесь завершения применения конфигурации')
        if action == 'client_apply':
            import client_panel,router_routes,re
            router_routes.check_token(data.get('client_token',[''])[0])
            rows=json.loads(data.get('clients',['[]'])[0]);baseline=data.get('baseline',[''])[0];original=data.get('rows_baseline',[''])[0]
            lease_requests=json.loads(data.get('lease_requests',['[]'])[0])
            lease_actions=json.loads(data.get('lease_actions',['[]'])[0])
            if not isinstance(rows,list) or len(rows)>512 or not re.fullmatch('[0-9a-f]{64}',baseline) or not re.fullmatch('[0-9a-f]{64}',original):raise ValueError('Некорректный черновик клиентов')
            if not isinstance(lease_requests,list) or len(lease_requests)>64:raise ValueError('Некорректный список DHCP-аренд')
            if not isinstance(lease_actions,list) or len(lease_actions)>64:raise ValueError('Некорректный список действий DHCP')
            if client_panel.rows_fingerprint(rows)==original and not lease_requests and not lease_actions:manifest.pop('clients',None)
            else:manifest['clients']={'rows':rows,'baseline':baseline,'lease_requests':lease_requests,'lease_actions':lease_actions}
            message='Клиенты сохранены в общий черновик'
        elif action == 'route_apply':
            from route_batch import fingerprint
            import router_routes
            router_routes.check_token(data.get("route_token",[""])[0])
            rows = json.loads(data.get('draft', ['[]'])[0])
            baseline = data.get('baseline', [''])[0]
            import re
            if not re.fullmatch('[0-9a-f]{64}',baseline) or not isinstance(rows,list) or len(rows)>512:raise ValueError('Некорректный черновик маршрутов')
            if fingerprint(rows) == baseline: manifest.pop('routes', None)
            else: manifest['routes'] = {'rows': rows, 'baseline': baseline}
            message = 'Маршруты сохранены в черновик'
        elif action == 'dns_save':
            # Keep unfinished table rows too; full validation belongs to Apply.
            fake_ip = data.get('fake_ip', ['0'])[-1] == '1'
            if 'groups' in data:
                from dns_groups import draft_groups

                groups = draft_groups(json.loads(data['groups'][0]))
                dns = {'version': 3, 'fake_ip': fake_ip, 'groups': groups}
            else:
                rows = json.loads(data.get('servers', ['[]'])[0])
                if not isinstance(rows, list) or len(rows) > 32: raise ValueError('Допустимо до 32 DNS-серверов')
                for row in rows:
                    if (not isinstance(row,dict) or not all(isinstance(row.get(key),str) for key in ('id','name','address','route'))
                            or type(row.get('enabled')) is not bool or any(len(row[key])>2048 for key in ('id','name','address','route'))):
                        raise ValueError('Некорректная строка DNS')
                    zones = row.get('zones', [])
                    if (not isinstance(zones, list) or len(zones) > 64
                            or any(not isinstance(zone, str) or len(zone) > 253 for zone in zones)):
                        raise ValueError('Укажите доменные имена DNS-зон.')
                dns = {'version': 2, 'fake_ip': fake_ip, 'servers': rows}
            manifest['writing'] = True
            token = VIEW.set(manifest)
            try:
                capture_write(ROOT/'rules/dns-settings.json', json.dumps(dns, ensure_ascii=False).encode())
            finally: VIEW.reset(token)
            message = 'DNS сохранены в черновик'
        elif action.startswith('route_'):
            raise ValueError('Сохраните полный черновик маршрутов перед применением')
        else:
            previous = load()
            manifest['writing'] = True
            token = VIEW.set(manifest)
            protected = provider_refs(state_path(ROOT/'rules/service-routes.json'))
            try:
                scope = NEW_SCENARIO_SCOPES.get(action)
                if action == 'scenario_create' or (scope and data.get(scope) == ['new']):
                    created_scenario = stage_scenario_creation(action, data)
                if action == 'scenario_create':
                    from scenario_panel import SCENARIO_CREATED
                    message = SCENARIO_CREATED
                else:
                    if created_scenario:
                        data[scope] = [created_scenario]
                        raw = urlencode(data, doseq=True)
                    message = execute({'path': '/action', 'body': raw})
                    if action == 'routing_save':
                        from quick_setup import confirmed_scenario
                        routing_scenario = confirmed_scenario()
                names = provider_refs(state_path(ROOT/'rules/service-routes.json'))
                if SCENARIO_SETTINGS not in manifest['files'] and SCENARIO_RULES not in manifest['files']:
                    manifest.pop('scenario_json_keys', None)
                elif action == 'scenario_json_save':
                    manifest['scenario_json_keys'] = sorted(set(manifest.get('scenario_json_keys', ())) |
                                                           {data['scenario'][0]})
                key = created_scenario or data.get(SCENARIO_SCOPES.get(action), [''])[0]
                deleting = action == 'scenario_delete'
                if key:
                    committed = prepare_inactive_scenario_commit(manifest, key, deleting=deleting)
                    if committed and not deleting:
                        message = SCENARIO_SAVED
            except Exception:
                VIEW.reset(token)
                clean_providers(manifest.get('obsolete_providers',[]),protected)
                clean_shadows(previous)
                raise
            else:
                VIEW.reset(token)
                created = set(manifest.get('created_providers',[])) | (names-provider_refs(ROOT/'rules/service-routes.json'))
                clean_providers(created,names)
                manifest['created_providers'] = sorted(created & names)
        save(manifest)
        if manifest.get('scenario_commit'):
            finish_scenario_commit(manifest)
        result = {'ok': True, 'message': message, **status()}
        if created_scenario:
            result['created_scenario'] = created_scenario
        if routing_scenario is not None:
            result['scenario'] = routing_scenario
        return result


def discard():
    with LOCK:
        manifest = load()
        if manifest.get('applying_job'):raise ValueError('Дождитесь завершения применения конфигурации')
        clean_providers(manifest.get('created_providers',[]))
        save({'files': {}, 'revision': manifest['revision']})
        return {'ok': True, **status()}


def pending_scheduler(manifest, stack):
    name = 'scheduler-tasks.json'
    entry = manifest['files'].get(name)
    if entry is None:
        return None, ()
    from scheduler import SCHEDULER, is_failover_task_id

    before = SCHEDULER.read()
    token = VIEW.set(manifest)
    try:
        after = SCHEDULER.read()
    finally:
        VIEW.reset(token)
    changed = tuple(sorted(key for key in before.keys() | after.keys() if before.get(key) != after.get(key)))
    if not all(is_failover_task_id(key) for key in changed):
        raise ValueError('Черновик может изменять только задачи автопереключения.')
    for key in changed:
        stack.enter_context(SCHEDULER.pause_failover(key))
    return (directory() / entry.get('file', name)).read_bytes(), changed


def apply(report=lambda _: None, after_commit=None, job_id=None, revision=None, *, discard_on_failure=False, finalize=None):
    from durable_io import write
    import route_batch
    import router_routes as rr
    with LOCK, rr.LOCK, ExitStack() as stack:
        manifest = load()
        if revision is not None and int(revision) != manifest['revision']: raise ValueError('Черновик изменился. Повторите применение.')
        if not status()['pending']:
            if finalize:
                finalize()
            return 'Изменений конфигурации нет'
        for name, entry in manifest['files'].items():
            if digest(active_bytes(name)) != entry['baseline']: raise ValueError('Действующая конфигурация изменилась: '+name+'. Отмените черновик и повторите изменения.')
        routes = manifest.get('routes')
        current = route_batch.snapshot()
        if routes and routes['baseline'] != route_batch.fingerprint(current): raise ValueError('Действующие маршруты изменились. Отмените черновик.')
        client_plan=None
        if manifest.get('clients'):
            import client_batch
            client_plan=client_batch.plan(manifest['clients']['rows'],manifest['clients']['baseline'],
                                          lease_requests=manifest['clients'].get('lease_requests',[]),
                                          lease_actions=manifest['clients'].get('lease_actions',[]))
        normalized_dns = None
        if 'dns-settings.json' in manifest['files']:
            from dns_panel import parse_settings, persistable
            dns = json.loads((directory()/manifest['files']['dns-settings.json'].get('file','dns-settings.json')).read_bytes())
            field = 'groups' if dns.get('version') == 3 else 'servers'
            normalized_dns = persistable(parse_settings(
                {field: [json.dumps(dns[field])], 'fake_ip': ['1' if dns['fake_ip'] else '0']}))
        scheduler_raw, changed_tasks = pending_scheduler(manifest, stack)
        provider_db = None
        changes = manifest.get('scenario_changes', {})
        entries = changes.get('provider', {})
        balancer_entries = changes.get('balancers', {})
        pool_entries = changes.get('profile_pools', {})
        if entries or balancer_entries or pool_entries:
            import proxy_manager
            from vpn_clients import LOCK as clients_lock
            from vpn_profile_runtime import validate_scenario_models
            from vpn_provider_scenario import prepare_draft_apply

            stack.enter_context(clients_lock)
            candidate = proxy_manager.read()
            scenario_nodes = prepare_draft_apply(candidate, entries)
            connection_nodes = []
            if balancer_entries:
                from vpn_balancers import apply_strategies

                connection_nodes.extend(apply_strategies(candidate, balancer_entries))
            if pool_entries:
                from vpn_balancers import apply_profile_settings

                connection_nodes.extend(apply_profile_settings(candidate, pool_entries))
            if scenario_nodes:
                validate_scenario_models(scenario_nodes)
            if connection_nodes:
                from vpn_profile_runtime import validate_connection_models

                # Only a scenario edit requires its GeoDAT files. Do not validate a profile twice.
                checked = {node['proxy']['name'] for node in scenario_nodes}
                remaining = {node['proxy']['name']: node for node in connection_nodes
                             if node['proxy']['name'] not in checked}
                if remaining:
                    validate_connection_models(list(remaining.values()))
            if scenario_nodes or balancer_entries or connection_nodes:
                provider_db = candidate
        if job_id is not None:
            manifest['applying_job'] = job_id
            if discard_on_failure:
                manifest['discard_on_failure'] = True
            write(directory()/'manifest.json',json.dumps(manifest,ensure_ascii=False).encode())
        report('Установка настроек из общего черновика')
        for name, entry in manifest['files'].items():
            if name != 'scheduler-tasks.json':
                write(ROOT/'rules'/name, (directory()/entry.get('file', name)).read_bytes())
        if provider_db is not None:
            proxy_manager.put(proxy_manager.DB, provider_db)
        if normalized_dns is not None:write(ROOT/'rules/dns-settings.json',json.dumps(normalized_dns,ensure_ascii=False).encode())
        def prepare():
            import boot_config
            if client_plan:
                import client_policy
                client_policy.save(client_plan['desired'])
            report('Сборка правил и списков доменов')
            boot_config.run(['python3', str(ROOT/'rules/build-service-routes.py')])
            from domain_provider import update_split
            update_split(root=ROOT, source='ru-blocked-source.txt' in manifest['files'], offline=True)
        data = {'route_token': [rr.TOKEN],
                'baseline': [route_batch.fingerprint(current)],
                'draft': [json.dumps(routes['rows'] if routes else current)]}
        def finalize_all():
            if scheduler_raw is not None:
                from scheduler import FILE, SCHEDULER

                with SCHEDULER.lock:
                    write(FILE, scheduler_raw)
            if finalize:
                finalize()

        def committed(callback):
            def finish():
                callback()
                if changed_tasks:
                    from scheduler import SCHEDULER

                    with SCHEDULER.lock:
                        tasks = SCHEDULER.read()
                        for task_id in changed_tasks:
                            if task_id not in tasks:
                                SCHEDULER.manual.discard(task_id)
                            SCHEDULER.finish_failover(task_id)
                clean_providers(set(manifest.get('obsolete_providers',[])) | set(manifest.get('created_providers',[])))
                # New edits made after the job completed must survive cleanup.
                with LOCK:
                    if load()['revision'] == manifest['revision']: discard()
            if after_commit: after_commit(finish)
            else: finish()
        route_batch.apply(data, report, committed, job_id, prepare=prepare, force=True, client_plan=client_plan,
                          finalize=finalize_all if scheduler_raw is not None or finalize else None)
        return 'Конфигурация применена: DNS, основной маршрут, домены, правила, IP-маршруты и клиенты.'
