"""Periodic tasks with transitions driven by each template's outputs."""

from collections import Counter
from contextlib import contextmanager
from graphlib import CycleError, TopologicalSorter
from http.client import HTTPException
import json
from operator import eq, ge, gt, le, lt, ne
from pathlib import Path
import re
from threading import Event, Lock, Thread
import time
from uuid import uuid4

from connection_template import (
    CONNECTION_STATUSES, DEFAULT_PARALLEL, DIRECT_CONNECTION, MAX_PARALLEL, MAX_TIMEOUT_SECONDS, _is_http_address,
)
from durable_io import write
from panel_events import CHANGES


FILE = Path('/etc/mihomo/rules/scheduler-tasks.json')
VPN_HEALTH_TASK_ID = 'vpn-health'
VPN_HEALTH_TASK_NAME = 'Проверка активных соединений VPN'
QUICK_SETUP_FAILOVER_TASK_ID = 'quick-setup-failover'
FAILOVER_TASK_PREFIX = 'scenario-failover-'
PROFILE_TEMPLATES = ('profile_probe', 'profile_rank')
OPERATORS = {'eq': eq, 'ne': ne, 'lt': lt, 'le': le, 'gt': gt, 'ge': ge}
PUBLISHED_OUTPUTS = {'success': 'boolean', 'time_ms': 'integer'}
TEMPLATES = {
    'check': {
        'name': 'Проверка соединения',
        'inputs': {
            'address': {'type': 'url', 'label': 'Адрес для проверки'},
            'channels': {'type': 'choices', 'default': []},
            'all_connections': {'type': 'boolean', 'default': False},
            'connection_status': {'type': 'option', 'label': 'Состояние соединений',
                                  'options': CONNECTION_STATUSES, 'default': 'all'},
            'subscriptions': {'type': 'choices', 'default': []},
            'routes': {'type': 'choices', 'default': []},
            'timeout_seconds': {'type': 'integer', 'label': 'Таймаут попытки, с', 'min': 1,
                                'max': MAX_TIMEOUT_SECONDS, 'default': 5},
            'retries': {'type': 'integer', 'label': 'Повторов после сбоя', 'min': 0, 'default': 4},
            'max_parallel': {'type': 'integer', 'label': 'Макс. одновременных проверок',
                             'min': 1, 'max': MAX_PARALLEL, 'default': DEFAULT_PARALLEL},
        },
        'outputs': {'success': 'boolean', 'time_ms': 'integer', 'successful_count': 'integer',
                    'failed_count': 'integer', 'empty_subscriptions_count': 'integer'},
    },
    'profile_probe': {
        'name': 'Проверка серверов профиля',
        'help': 'Добавляйте группы и отдельные серверы в пул. При значении 1 серверы проверяются по очереди, при 4 — до четырёх одновременно. Отбор начинается после завершения всей серии.',
        'inputs': {
            'sources': {'type': 'sources', 'label': 'Группы и серверы', 'default': []},
            # Legacy single-group bindings keep their public result keys until membership changes.
            'profile': {'type': 'profile', 'label': 'Профиль подписки', 'default': ''},
            'group': {'type': 'group', 'label': 'Группа балансировки', 'default': ''},
            'address': {'type': 'probe_url', 'label': 'Адрес для проверки', 'default': ''},
            'mode': {'type': 'option', 'label': 'Оценка задержки',
                     'options': {'burst': 'По серии замеров', 'simple': 'По последнему замеру'}, 'default': 'burst'},
            'parallel': {'type': 'integer', 'label': 'Одновременных проверок', 'min': 1, 'max': 16, 'default': 4},
            'timeout_ms': {'type': 'integer', 'label': 'Таймаут, мс', 'min': 1, 'max': 60000, 'default': 5000},
            'sampling': {'type': 'integer', 'label': 'Размер выборки', 'min': 1, 'max': 128, 'default': 3},
        },
        'outputs': {'success': 'boolean', 'successful_count': 'integer', 'failed_count': 'integer',
                    'time_ms': 'integer'},
    },
    'profile_rank': {
        'name': 'Отбор серверов профиля',
        'help': 'По серии замеров сравнивается разброс задержки, при равенстве — средняя задержка. По последнему замеру выигрывает меньшая задержка. Пороги могут расширить пул сверх цели. Оставьте их пустыми, чтобы ограничить размер пула.',
        'inputs': {
            'probe_step': {'type': 'probe_step', 'label': 'Шаг проверки'},
            'expected': {'type': 'integer', 'label': 'Целевой размер пула', 'min': 0, 'default': 1},
            'max_rtt_ms': {'type': 'number', 'label': 'Максимальная задержка, мс',
                           'min': 0, 'max': 60000, 'default': 0},
            'tolerance': {'type': 'number', 'label': 'Допустимая доля ошибок, %',
                          'min': 0, 'max': 100, 'default': 0},
            'fallback': {'type': 'fallback', 'label': 'Резервный сервер', 'default': ''},
            'baselines': {'type': 'delays', 'label': 'Пороги расширения пула, мс', 'default': []},
            'costs': {'type': 'weights', 'label': 'Поправки по серверам', 'default': {}},
        },
        'outputs': {'success': 'boolean', 'selected_count': 'integer', 'changed': 'boolean'},
    },
    'channel': {
        'name': 'Смена активного канала',
        'inputs': {'route': {'type': 'route', 'label': 'Основной маршрут'}},
        'outputs': {'success': 'boolean'},
    },
    'scenario': {
        'name': 'Смена активного сценария',
        'inputs': {'scenario': {'type': 'scenario', 'label': 'Сценарий'}},
        'outputs': {'success': 'boolean', 'job_id': 'integer'},
    },
    'failover_transition': {
        'name': 'Смена сценария и маршрута',
        'managed': True,
        'inputs': {
            'route': {'type': 'route', 'label': 'Основной маршрут'},
            'scenario': {'type': 'scenario', 'label': 'Сценарий'},
            'source_scenario': {'type': 'scenario', 'label': 'Исходный сценарий'},
        },
        'outputs': {'success': 'boolean', 'job_id': 'integer'},
    },
    'active_scenario': {
        'name': 'Прочитать активный сценарий',
        'inputs': {},
        'outputs': {'scenario': 'scenario'},
    },
    'subscription_status': {
        'name': 'Проверка лимита и срока подписки',
        'inputs': {'subscription': {'type': 'subscription', 'label': 'Подписка'}},
        'outputs': {
            'known': 'boolean', 'limit_reached': 'boolean', 'expired': 'boolean',
            'ended': 'boolean', 'usable': 'boolean',
            'used_bytes': 'integer', 'limit_bytes': 'integer',
            'remaining_bytes': 'integer', 'remaining_mib': 'integer',
            'remaining_seconds': 'integer', 'expires_at': 'integer',
        },
    },
    'subscription_state': {
        'name': 'Включение и отключение подписки',
        'inputs': {
            'subscription': {'type': 'subscription', 'label': 'Подписка'},
            'enabled': {'type': 'boolean', 'label': 'Действие',
                        'options': {'true': 'Включить', 'false': 'Отключить'}},
        },
        'outputs': {'success': 'boolean'},
    },
    'subscription_switch': {
        'name': 'Смена подписки',
        'managed': True,
        'inputs': {
            'source_subscription': {'type': 'subscription', 'label': 'Основная подписка'},
            'target_subscription': {'type': 'subscription', 'label': 'Резервная подписка'},
            'target_route': {'type': 'route', 'label': 'Резервный балансировщик'},
        },
        'outputs': {'success': 'boolean'},
    },
}


def input_value(value, field):
    kind = field['type']
    if kind == 'sources':
        from profile_pool_settings import checked_sources
        return checked_sources(value, allow_empty=True)
    if kind in ('probe_url', 'delays', 'weights', 'fallback'):
        from profile_pool_settings import checked_field
        return checked_field(kind, value)
    if kind == 'number':
        if type(value) in (float, int) and field['min'] <= value <= field['max']:
            return value
    elif kind == 'integer':
        if type(value) is int and value >= field['min'] and ('max' not in field or value <= field['max']):
            return value
    elif kind == 'url':
        if _is_http_address(value):
            return value
    elif kind == 'choices':
        if isinstance(value, list) and all(isinstance(item, str) and item.strip() for item in value):
            return list(dict.fromkeys(value))
    elif kind == 'boolean':
        if type(value) is bool:
            return value
    elif kind == 'option':
        if isinstance(value, str) and value in field['options']:
            return value
    elif isinstance(value, str) and value.strip():
        return value
    raise ValueError('Укажите допустимое значение каждого входа шага.')


def validate(raw, *, profile_pool=False):
    if not isinstance(raw, dict):
        raise ValueError('Некорректная задача.')
    name = raw.get('name')
    interval = raw.get('interval')
    enabled = raw.get('enabled')
    steps = raw.get('steps')
    owner = raw.get('owner_scenario')
    if not isinstance(name, str) or not name.strip() or type(enabled) is not bool:
        raise ValueError('Укажите название задачи.')
    if type(interval) is not int or not 1 <= interval < 2**53:
        raise ValueError('Интервал должен быть положительным целым числом секунд.')
    if not isinstance(steps, list) or not steps:
        raise ValueError('Добавьте хотя бы один шаг.')
    if owner is not None and (not isinstance(owner, str) or not owner.strip()):
        raise ValueError('Неизвестный сценарий маршрутизации')

    clean = {}
    for step in steps:
        if not isinstance(step, dict):
            raise ValueError('Некорректный шаг.')
        key = step.get('id')
        template = step.get('template')
        if not isinstance(key, str) or not key or key in clean or not isinstance(template, str) or template not in TEMPLATES:
            raise ValueError('Выберите шаблон для каждого шага.')
        if profile_pool and template not in PROFILE_TEMPLATES:
            raise ValueError('Эта задача управляется балансировщиком.')
        spec = TEMPLATES[template]
        inputs = step.get('inputs')
        if not isinstance(inputs, dict):
            raise ValueError('Заполните входы шага.')
        if template == 'check':
            inputs = dict(inputs)
            inputs.setdefault('channels', [inputs['channel']] if 'channel' in inputs else [])
            inputs.setdefault('subscriptions', [])
            inputs.setdefault('routes', [])
            inputs.setdefault('max_parallel', DEFAULT_PARALLEL)
            inputs.setdefault('all_connections', False)
            inputs.setdefault('connection_status', 'all')
        elif template == 'channel' and 'route' not in inputs:
            channel = inputs.get('channel')
            if isinstance(channel, str) and channel.strip():
                inputs = {'route': 'CHANNEL-' + channel}
        if template == 'profile_probe':
            inputs = {'sources': [], 'parallel': 4, **inputs}
            if inputs['sources'] and not profile_pool:
                if inputs.get('profile') or inputs.get('group'):
                    raise ValueError('Выберите группу или сервер.')
                inputs.update(profile='', group='')
        if template == 'profile_rank':
            source = inputs.get('probe_step')
            if not isinstance(source, str) or clean.get(source, {}).get('template') != 'profile_probe':
                raise ValueError('Выберите предшествующий шаг проверки серверов профиля.')
        inputs = {field: input_value(inputs.get(field), rules) for field, rules in spec['inputs'].items()
                  if not (profile_pool and field == 'profile')
                  and not (template == 'profile_probe' and inputs.get('sources') and not profile_pool
                           and field in ('profile', 'group'))}
        if template == 'check':
            if not (inputs['all_connections'] or inputs['channels'] or inputs['subscriptions'] or inputs['routes']):
                raise ValueError('Выберите соединение, подписку или балансировщик.')
            if any(route != 'LOADBALANCE' and not route.startswith('BAL-') for route in inputs['routes']):
                raise ValueError('Выберите балансировщик.')
        if template == 'subscription_switch':
            if inputs['source_subscription'] == inputs['target_subscription']:
                raise ValueError('Выберите разные основную и резервную подписки.')
            if not inputs['target_route'].startswith('BAL-'):
                raise ValueError('Выберите резервный балансировщик.')
        conditions = step.get('conditions', [])
        if not isinstance(conditions, list):
            raise ValueError('Некорректные условия перехода.')
        branches = []
        for condition in conditions:
            if not isinstance(condition, dict):
                raise ValueError('Некорректное условие перехода.')
            output, op, value = (condition.get(k) for k in ('output', 'op', 'value'))
            reference = condition.get('reference')
            outputs = spec['outputs']
            if reference is not None:
                reference_keys = ('task', 'channel')
                if isinstance(reference, dict) and 'step' in reference:
                    reference_keys += ('step',)
                if not isinstance(reference, dict) or not all(isinstance(reference.get(key), str)
                                                              and reference[key].strip()
                                                              for key in reference_keys):
                    raise ValueError('Выберите задачу и соединение для условия.')
                outputs = PUBLISHED_OUTPUTS
            kind = outputs.get(output) if isinstance(output, str) else None
            numeric_value = kind == 'integer' and type(value) is int
            equality_value = ((kind == 'boolean' and type(value) is bool) or
                              (kind == 'scenario' and isinstance(value, str) and bool(value.strip())))
            if (not isinstance(op, str) or op not in OPERATORS or
                    not (numeric_value or (equality_value and op in {'eq', 'ne'}))):
                raise ValueError('Выберите выход шага и подходящее условие.')
            branch = {'output': output, 'op': op, 'value': value, 'next': condition.get('next', '')}
            if reference is not None:
                branch['reference'] = {key: reference[key] for key in reference_keys}
            branches.append(branch)
        clean[key] = {'id': key, 'template': template, 'inputs': inputs, 'conditions': branches,
                      'next': step.get('next', '')}

    graph = {}
    for key, step in clean.items():
        destinations = [step['next'], *(rule['next'] for rule in step['conditions'])]
        if any(not isinstance(dest, str) or (dest and dest not in clean) for dest in destinations):
            raise ValueError('Переход ведёт к отсутствующему шагу.')
        graph[key] = [dest for dest in destinations if dest]
    try:
        TopologicalSorter(graph).prepare()
    except CycleError:
        raise ValueError('Переходы образуют цикл. Повтор задачи задаётся её интервалом.') from None
    task = {'name': name.strip(), 'interval': interval, 'enabled': enabled, 'steps': list(clean.values())}
    if owner is not None:
        task['owner_scenario'] = owner
    return task


def default_profile_flow():
    return [{'id': 'probe', 'next': 'rank', 'conditions': []},
            {'id': 'rank', 'next': '', 'conditions': []}]


def profile_steps(group, values, flow=None):
    """Build the profile-owned pair from the same input specifications as user tasks."""
    steps = []
    for template, transition in zip(PROFILE_TEMPLATES, flow or default_profile_flow()):
        fields = TEMPLATES[template]['inputs']
        inputs = {key: values[key] for key in fields if key in values}
        if template == 'profile_probe':
            inputs['group'] = group
        else:
            inputs['probe_step'] = 'probe'
        steps.append({'id': transition['id'], 'template': template, 'inputs': inputs,
                      'next': transition['next'], 'conditions': transition['conditions']})
    return steps


def checked_profile_flow(group, values, flow):
    """Scheduling belongs to the profile. Edges and conditions use the common graph validator."""
    if not isinstance(flow, list) or len(flow) != 2:
        raise ValueError('Некорректная задача.')
    for item, original in zip(flow, default_profile_flow()):
        if (not isinstance(item, dict) or item.keys() != original.keys()
                or item['id'] != original['id'] or item['next'] not in ('', 'rank')):
            raise ValueError('Некорректная задача.')
    if flow[1] != default_profile_flow()[1]:
        raise ValueError('Некорректная задача.')
    task = validate({'name': group, 'interval': 1, 'enabled': True,
                     'steps': profile_steps(group, values, flow)}, profile_pool=True)
    return [{k: step[k] for k in ('id', 'next', 'conditions')} for step in task['steps']]


def check_profile_bindings(task):
    """Bind on save. A feed update must never make loading the scheduler file fail."""
    if not any(step['template'] in PROFILE_TEMPLATES for step in task['steps']):
        return
    import profile_pool_settings as settings
    from proxy_manager import read
    from vpn_balancers import _profile_group

    db = read()
    checked = {}
    for step in task['steps']:
        inputs = step['inputs']
        if step['template'] == 'profile_probe':
            if inputs.get('sources'):
                from profile_task_steps import source_model
                model, _ = source_model(db, inputs['sources'])
                group = model['policy']['balancer_tag']
            else:
                _, node, _ = _profile_group(db, inputs['profile'])
                model = settings.selected_model(node['provider_profile'], inputs)
                group = inputs['group']
            if not settings.members(model, group):
                raise ValueError('Группа серверов изменилась. Обновите страницу.')
            if inputs['address'] == settings.public_address(model['policy']):
                inputs['address'] = ''
            checked[step['id']] = model, group
        elif step['template'] == 'profile_rank':
            model, group = checked[inputs['probe_step']]
            settings.make_settings(model, group, {k: v for k, v in inputs.items() if k != 'probe_step'})


def run(task, execute, published=None, *, published_steps=None, profile_run=None):
    published = published or {}
    published_steps = published_steps or {}
    steps = {step['id']: step for step in task['steps']}
    key = task['steps'][0]['id']
    trace = []
    while key:
        step = steps[key]
        error = ''
        try:
            if profile_run is not None and step['template'] in PROFILE_TEMPLATES:
                result = profile_run.execute(key, step['template'], step['inputs'])
            else:
                result = execute(step['template'], step['inputs'])
        except Exception as exc:
            result = {'success': False}
            if step['template'] == 'check':
                result['time_ms'] = -1
            elif step['template'] == 'subscription_status':
                result = {'known': False}
            error = str(exc) or type(exc).__name__
        target = step['next']
        for condition in step['conditions']:
            source = result
            if reference := condition.get('reference'):
                task_id = reference['task']
                if source_step := reference.get('step'):
                    source = published_steps.get(task_id, {}).get(source_step, {})
                else:
                    source = published.get(task_id, {})
                source = source.get(reference['channel'], {})
            value = source.get(condition['output'])
            compare = condition['value']
            if type(value) is type(compare) and OPERATORS[condition['op']](value, compare):
                target = condition['next']
                break
        # A failed measurement cycle has no new sample to rank. A completed
        # cycle with zero healthy servers still needs the configured fallback.
        if error and step['template'] == 'profile_probe' and profile_run is None:
            target = ''
        trace.append({'step': key, 'output': result, 'next': target, 'error': error})
        key = target
    return trace


def vpn_health_step(inputs):
    return {'id': 'check', 'template': 'check', 'conditions': [], 'next': '',
            'inputs': {**inputs, 'channels': [], 'subscriptions': [], 'routes': [],
                       'all_connections': True, 'connection_status': 'active'}}


def fixed_vpn_health(task, default_step=None):
    step = next((step for step in task['steps'] if step['template'] == 'check'), default_step)
    if step is not None:
        return {**task, 'name': VPN_HEALTH_TASK_NAME, 'steps': [vpn_health_step(step['inputs'])]}
    return None


def scenario_targets(task):
    return {step['inputs']['scenario'] for step in task['steps']
            if step['template'] in {'scenario', 'failover_transition'}}


def references_scenario(task, scenario):
    return task.get('owner_scenario') == scenario or scenario in scenario_targets(task)


def require_available_scenarios(task, settings=None):
    from quick_scenarios import scenario_id
    from routing_panel import read_settings

    targets = scenario_targets(task)
    if not targets:
        return
    if settings is None:
        settings = read_settings()
    for key in sorted(targets):
        try:
            scenario_id(key, settings)
        except ValueError:
            raise ValueError(f'Сценарий задачи не найден. Выберите другой сценарий. ({key})') from None


def is_failover_task_id(key):
    return isinstance(key, str) and (key == QUICK_SETUP_FAILOVER_TASK_ID or
                                     re.fullmatch(FAILOVER_TASK_PREFIX + r'[0-9a-f]{32}', key) is not None)


def failover_sources(task):
    sources = task.get('failover_sources')
    if isinstance(sources, dict) and all(isinstance(sources.get(role), str) and sources[role].strip()
                                         for role in ('primary', 'reserve')):
        return {role: sources[role] for role in ('primary', 'reserve')}
    return None


def encode_tasks(tasks):
    return json.dumps({'version': 1, 'tasks': tasks}, ensure_ascii=False).encode()


class Scheduler:
    def __init__(self):
        self.lock = Lock()
        self.wake = Event()
        self.due = {}
        self.manual = set()
        self.latest = {}
        self.published = {}
        self.published_steps = {}
        self.running = None
        self.running_task = None
        self.profile_tasks = {}
        self.profile_running = set()
        self.profile_history = {}
        self.vpn_health_defaults = None
        self.failover_pauses = {}

    def _load(self):
        from configuration_draft import state_path
        from quick_failover import migrate_legacy_task

        try:
            data = json.loads(state_path(FILE).read_bytes())
        except FileNotFoundError:
            data = {}
        if not isinstance(data, dict):
            raise ValueError('Некорректное расписание.')
        initialized = data.get('version') == 1
        data = data.get('tasks') if initialized else data
        if not isinstance(data, dict):
            raise ValueError('Некорректное расписание.')
        tasks = {key: {**validate(task), 'revision': task.get('revision', 0)} for key, task in data.items()}
        for key, raw in data.items():
            if not is_failover_task_id(key):
                continue
            if sources := failover_sources(raw):
                tasks[key]['failover_sources'] = sources
            tasks[key] = migrate_legacy_task(tasks[key])
        if self.vpn_health_defaults is not None:
            saved = tasks.get(VPN_HEALTH_TASK_ID)
            defaults = self.vpn_health_defaults
            fixed = fixed_vpn_health(saved, defaults['steps'][0]) if saved is not None else defaults
            tasks[VPN_HEALTH_TASK_ID] = fixed
            initialized = initialized and saved == fixed
        return tasks, initialized

    def read(self):
        return self._load()[0]

    def _write(self, tasks):
        write(FILE, encode_tasks(tasks))

    def initialize_vpn_health(self, address):
        with self.lock:
            self.vpn_health_defaults = {**validate({
                'name': VPN_HEALTH_TASK_NAME,
                'enabled': True,
                'interval': 120,
                'steps': [vpn_health_step({'address': address, 'timeout_seconds': 5,
                                           'retries': 0, 'max_parallel': DEFAULT_PARALLEL})],
            }), 'revision': 1}
            tasks, initialized = self._load()
            if not initialized:
                self._write(tasks)
            if tasks[VPN_HEALTH_TASK_ID]['enabled']:
                self.manual.add(VPN_HEALTH_TASK_ID)

    def vpn_health(self):
        with self.lock:
            return {name: result['time_ms'] for name, result in self.published.get(VPN_HEALTH_TASK_ID, {}).items()}

    @contextmanager
    def pause_failover(self, task_id):
        if not is_failover_task_id(task_id):
            raise ValueError('Некорректный идентификатор автопереключения.')
        with self.lock:
            if self.running == task_id:
                raise ValueError('Дождитесь завершения задачи автопереключения.')
            self.failover_pauses[task_id] = self.failover_pauses.get(task_id, 0) + 1
        try:
            yield
        finally:
            with self.lock:
                remaining = self.failover_pauses[task_id] - 1
                if remaining:
                    self.failover_pauses[task_id] = remaining
                else:
                    del self.failover_pauses[task_id]
            self.wake.set()

    def set_failover(self, task_id, raw, *, expected_revision=None):
        from configuration_draft import applied

        with applied(), self.lock:
            tasks, changed = self._prepare_failover(task_id, raw, expected_revision=expected_revision)
            if changed:
                self._write(tasks)
                self.finish_failover(task_id)

    def prepare_failover(self, task_id, raw, *, expected_revision=None, settings=None):
        """Return the scheduler file for a joint scenario and task commit while holding self.lock."""
        tasks, _ = self._prepare_failover(task_id, raw, expected_revision=expected_revision, settings=settings)
        return encode_tasks(tasks)

    def _prepare_failover(self, task_id, raw, *, expected_revision, settings=None):
        from quick_failover import scenario_pair

        if not is_failover_task_id(task_id):
            raise ValueError('Некорректный идентификатор автопереключения.')
        if self.running == task_id:
            raise ValueError('Дождитесь завершения задачи автопереключения.')
        task = validate(raw)
        if sources := failover_sources(raw):
            task['failover_sources'] = sources
        pair = scenario_pair(task, task_id=task_id)
        if not pair or task.get('owner_scenario') != pair.primary:
            raise ValueError('Укажите основной и резервный сценарии автопереключения.')
        require_available_scenarios(task, settings)
        tasks = self.read()
        previous = tasks.get(task_id, {})
        revision = previous.get('revision', 0)
        if expected_revision is not None and revision != expected_revision:
            raise ValueError('Задача уже изменена. Откройте её заново.')
        if previous == {**task, 'revision': revision}:
            return tasks, False
        tasks[task_id] = {**task, 'revision': revision + 1}
        return tasks, True

    def finish_failover(self, task_id):
        """Forget results computed for the previous definition while holding self.lock."""
        self.due.pop(task_id, None)
        self._forget_results(task_id)
        self.wake.set()

    def _forget_results(self, task_id):
        self.profile_history.pop(task_id, None)
        self.latest.pop(task_id, None)
        self.published.pop(task_id, None)
        self.published_steps.pop(task_id, None)

    def owned_scenario_tasks(self, scenario):
        with self.lock:
            rows = []
            for key, task in self.read().items():
                if task.get('owner_scenario') == scenario:
                    status = ('Выполняется' if key == self.running else 'В очереди' if key in self.manual
                              else 'Включено' if task['enabled'] else 'Отключено')
                    rows.append((key, task['name'], status))
            return sorted(rows, key=lambda row: row[1].casefold())

    def active_scenario_tasks(self, scenario):
        with self.lock:
            return self.scenario_task_references((scenario,), self.read())

    def scenario_task_references(self, scenarios, tasks):
        """Find active dependencies in the supplied task set while holding self.lock."""
        references = {key: task['name'] for key, task in tasks.items()
                      if (task['enabled'] or key in self.manual)
                      and any(references_scenario(task, scenario) for scenario in scenarios)}
        if self.running_task and any(references_scenario(self.running_task, scenario) for scenario in scenarios):
            references[self.running] = self.running_task['name']
        return sorted(references.values(), key=str.casefold)

    def change(self, request):
        from configuration_draft import applied
        from quick_scenarios import scenario_id

        action, key = request.get('action'), request.get('id')
        if not isinstance(action, str):
            raise ValueError('Некорректная операция планировщика.')
        if isinstance(key, str) and key.startswith('pool-'):
            with self.lock:
                if key not in self.profile_tasks:
                    raise ValueError('Задача не найдена.')
                if action != 'run':
                    raise ValueError('Эта задача управляется балансировщиком.')
                if key in self.profile_running or key in self.manual:
                    raise ValueError('Задача уже выполняется.')
                self.manual.add(key)
                self.profile_tasks[key][1].set()
                return key
        with applied(), self.lock:
            tasks = self.read()
            if key is not None and (not isinstance(key, str) or key not in tasks):
                raise ValueError('Задача не найдена.')
            if action == 'delete' and key == VPN_HEALTH_TASK_ID:
                raise ValueError('Встроенную задачу проверки VPN нельзя удалить.')
            if key and action in {'save', 'delete', 'set_enabled'} and request.get('revision') != tasks[key]['revision']:
                raise ValueError('Задача уже изменена. Откройте её заново.')
            if action == 'save':
                task = validate(request.get('task'))
                check_profile_bindings(task)
                if key:
                    task.pop('owner_scenario', None)
                    if owner := tasks[key].get('owner_scenario'):
                        task['owner_scenario'] = owner
                    if sources := tasks[key].get('failover_sources'):
                        if task['steps'] != tasks[key]['steps']:
                            raise ValueError('Шаги автопереключения меняются в разделе «Сценарии».')
                        task['failover_sources'] = sources
                elif owner := task.get('owner_scenario'):
                    scenario_id(owner)
                if key == VPN_HEALTH_TASK_ID and task != fixed_vpn_health(task):
                    raise ValueError('Название, состав и условия встроенной задачи проверки VPN фиксированы.')
                if task['enabled'] or key in self.manual:
                    require_available_scenarios(task)
                task['revision'] = tasks[key]['revision'] + 1 if key else 1
                key = key or uuid4().hex
                tasks[key] = task
                self._write(tasks)
                self.due.pop(key, None)
                self._forget_results(key)
            elif action == 'set_enabled' and key and type(request.get('enabled')) is bool:
                task = tasks[key]
                if task['enabled'] != request['enabled']:
                    if request['enabled']:
                        require_available_scenarios(task)
                    tasks[key] = {**task, 'enabled': request['enabled'], 'revision': task['revision'] + 1}
                    self._write(tasks)
                    self.due.pop(key, None)
            elif action == 'delete' and key:
                if key == self.running:
                    raise ValueError('Дождитесь завершения задачи.')
                del tasks[key]
                self._write(tasks)
                self.due.pop(key, None)
                self.manual.discard(key)
                self._forget_results(key)
            elif action == 'run' and key:
                if key == self.running:
                    raise ValueError('Задача уже выполняется.')
                require_available_scenarios(tasks[key])
                self.manual.add(key)
            else:
                raise ValueError('Некорректная операция планировщика.')
        self.wake.set()
        return key

    def snapshot(self):
        from quick_failover import scenario_pair

        with self.lock:
            tasks = self.read()
            pairs = [pair._asdict() for key, task in tasks.items() if is_failover_task_id(key)
                     if (pair := scenario_pair(task, task_id=key))]
            tasks.update({key: task for key, (task, _) in self.profile_tasks.items()})
            return {'tasks': tasks, 'running': self.running, 'manual': sorted(self.manual),
                    'profile_running': sorted(self.profile_running),
                    'scenario_pairs': pairs,
                    'latest': {key: self.latest[key] for key in tasks if key in self.latest},
                    'published': {key: self.published[key] for key in tasks if key in self.published},
                    'published_steps': {key: self.published_steps[key] for key in tasks if key in self.published_steps}}

    def _publish(self, key, trace):
        """Publish the complete trace and unambiguous per-channel results under self.lock."""
        by_step = {step['step']: results for step in trace
                   if (results := step['output'].get('results')) is not None}
        counts = Counter(channel for results in by_step.values() for channel in results)
        channels = {channel: value for results in by_step.values() for channel, value in results.items()
                    if counts[channel] == 1}
        self.latest[key] = {'finished': time.time(), 'steps': trace}
        self.published[key] = channels
        self.published_steps[key] = by_step

    def run_profile(self, key, task, execute, next_delay, alive):
        """Run in the profile's worker. Its policy, not the scheduler file, owns this task."""
        definition = validate(task, profile_pool=True)
        if (not key.startswith('pool-') or not definition['enabled'] or
                tuple(step['template'] for step in definition['steps']) != PROFILE_TEMPLATES):
            raise ValueError('Некорректная задача.')
        definition.update(profile_pool=True, profile_tags=list(task.get('profile_tags', ())),
                          profile_labels=dict(task.get('profile_labels', {})), revision=1)
        wake = Event()
        registration = (definition, wake)
        with self.lock:
            if not alive():
                return
            if previous := self.profile_tasks.get(key):
                previous[1].set()
            self.profile_tasks[key] = registration
            self.manual.discard(key)
            self.profile_running.discard(key)
            self._forget_results(key)

        def step(template, inputs):
            with self.lock:
                if self.profile_tasks.get(key) is not registration:
                    return {'success': False}
            if not alive():
                return {'success': False}
            if manual and template == 'profile_probe':
                inputs = {**inputs, 'force': True}
            return execute(template, inputs)

        try:
            while alive():
                delay = next_delay()
                with self.lock:
                    if self.profile_tasks.get(key) is not registration:
                        return
                    manual = key in self.manual
                    if manual or delay <= 0:
                        self.manual.discard(key)
                        self.profile_running.add(key)
                if not manual and delay > 0:
                    wake.wait(min(1, delay))
                    wake.clear()
                    continue
                with self.lock:
                    published, by_step = self.published.copy(), self.published_steps.copy()
                trace = run(definition, step, published, published_steps=by_step)
                with self.lock:
                    if self.profile_tasks.get(key) is not registration:
                        return
                    self._publish(key, trace)
                    self.profile_running.discard(key)
                if any(row['error'] for row in trace):
                    wake.wait(1)
                    wake.clear()
        finally:
            # A replacement worker may already be running under the same channel ID.
            with self.lock:
                if self.profile_tasks.get(key) is registration:
                    del self.profile_tasks[key]
                    self.profile_running.discard(key)
                    self.manual.discard(key)
                    self._forget_results(key)

    def start(self, queue, probe, get_channels):
        Thread(target=self._loop, args=(queue, probe, get_channels), name='task-scheduler', daemon=True).start()

    def _loop(self, queue, probe, get_channels=None):
        def execute(template, inputs):
            if is_failover_task_id(key) and template == 'channel':
                return execute_template(template, inputs, queue, probe, get_channels, require_clean_draft=True)
            return execute_template(template, inputs, queue, probe, get_channels)

        while not queue.stop.is_set():
            chosen = None
            try:
                with self.lock:
                    tasks = self.read()
                    now = time.monotonic()
                    for key, task in tasks.items():
                        if task['enabled']:
                            self.due.setdefault(key, now + task['interval'])
                        else:
                            self.due.pop(key, None)
                        if chosen is None and (key in self.manual or self.due.get(key, now + 1) <= now):
                            if is_failover_task_id(key) and (
                                    key in self.failover_pauses or queue.mutation_lock.locked()):
                                continue
                            chosen = key, task
                    if chosen:
                        self.running, self.running_task = chosen
                        self.manual.discard(self.running)
                        sources = tasks.keys() | self.profile_tasks.keys()
                        published = {key: self.published[key] for key in sources if key in self.published}
                        published_steps = {key: self.published_steps[key] for key in sources if key in self.published_steps}
                if chosen is None:
                    self.wake.wait(1)
                    self.wake.clear()
                    continue
                key, task = chosen
                profile_run = None
                if any(step['template'] in PROFILE_TEMPLATES for step in task['steps']):
                    from profile_task_steps import ProfileRun
                    with self.lock:
                        revision, history = self.profile_history.get(key, (None, {}))
                        if revision != task['revision']:
                            history = {}
                            self.profile_history[key] = task['revision'], history
                    profile_run = ProfileRun(history, task['interval'])
                trace = run(task, execute, published, published_steps=published_steps, profile_run=profile_run)
                with self.lock:
                    current = self.read().get(key)
                    if current == task:
                        self._publish(key, trace)
                    if current and current['enabled']:
                        self.due[key] = time.monotonic() + current['interval']
                    else:
                        self.due.pop(key, None)
                    self.running = None
                    self.running_task = None
                if key == VPN_HEALTH_TASK_ID:
                    CHANGES.publish('vpn')
            except Exception as error:
                print('Task scheduler:', type(error).__name__, flush=True)
                queue.stop.wait(1)
            finally:
                if chosen and self.running is not None:
                    with self.lock:
                        self.running = None
                        self.running_task = None


def execute_template(template, inputs, queue, probe, get_channels=None, *, require_clean_draft=False):
    if template == 'subscription_status':
        from subscription_tasks import status
        return status(inputs['subscription'], queue=queue)
    if template == 'subscription_state':
        from subscription_tasks import set_state
        return set_state(**inputs, queue=queue)
    if template == 'subscription_switch':
        from subscription_tasks import switch
        return {'success': switch(**inputs, queue=queue)}
    if template == 'active_scenario':
        from configuration_draft import applied
        from provider_priority import primary_scenario
        from routing_panel import read_settings

        with applied():
            return {'scenario': primary_scenario(read_settings())}
    if template == 'check':
        from configuration_draft import applied
        from connection_template import run_group
        from proxy_manager import read
        from routing_panel import api_json
        from vpn_balancers import connection_members

        params = dict(inputs)
        routes = params.pop('routes', [])
        needs_inventory = inputs['all_connections'] or inputs['connection_status'] != 'all'
        with applied():
            db = read()
            runtime_channels = get_channels() if get_channels and needs_inventory else ()
            balancers = {}
            if routes:
                try:
                    proxies = api_json('/proxies').get('proxies', {})
                except (OSError, ValueError, HTTPException):
                    proxies = {}
                known = {'LOADBALANCE', *db.get('balancers', {})}
                balancers = {route: connection_members(route, proxies) if route in known else [] for route in routes}
        return run_group(**params, db=db, probe=probe, runtime_channels=runtime_channels, balancers=balancers)
    if template == 'channel':
        from configuration_draft import LOCK, status
        from task_templates import change_main_route
        with queue.mutation_lock, LOCK:
            if require_clean_draft and status()['pending']:
                raise ValueError('Смена маршрута прервана из-за черновика конфигурации.')
            return change_main_route(inputs['route'])
    from task_templates import change_scenario
    options = ({'route': inputs['route'], 'source_scenario': inputs['source_scenario']}
               if template == 'failover_transition' else {})
    result = change_scenario(inputs['scenario'], queue=queue, **options)
    if 'job_id' not in result:
        return result
    job = result['job_id']
    while not queue.stop.is_set():
        with queue.db() as db:
            row = db.execute('SELECT status FROM jobs WHERE id=?', (job,)).fetchone()
        if row is None:
            break
        if row['status'] in {'done', 'failed', 'cancelled'}:
            return {'success': row['status'] == 'done', 'job_id': job}
        queue.stop.wait(0.25)
    return {'success': False, 'job_id': job}


SCHEDULER = Scheduler()


def render_profile_templates():
    """Render the reference from the same fields used for validation and editing."""
    from html import escape
    from ui_i18n import text

    def title(label):
        return escape(text(label))

    cards = []
    for template in PROFILE_TEMPLATES:
        spec = TEMPLATES[template]
        inputs = ''.join(f'<dd><code>{key}</code> — {title(field["label"])}</dd>'
                         for key, field in spec['inputs'].items() if field['type'] not in ('profile', 'group'))
        outputs = ''.join(f'<dd><code>{key}</code> · {kind}</dd>' for key, kind in spec['outputs'].items())
        if template == 'profile_probe':
            outputs += '<dd><code>results</code> · ' + title('Результаты по тегам серверов доступны в условиях других задач.') + '</dd>'
            notes = ['Задача профиля запускается вместе с ним. Вручную проверяются все его участники, по расписанию — те, для кого подошёл срок. В пользовательской задаче каждый запуск проверяет весь пул. Размер выборки задаёт число последних замеров на сервер.']
        else:
            outputs += '<dd><code>selected</code> · ' + title('Выбранные серверы') + '</dd>'
            notes = [
                'Максимальная задержка и допустимая доля ошибок исключают неподходящие серверы. Ноль отключает соответствующий фильтр. Доля ошибок учитывается только при оценке по серии замеров.',
                'При оценке по серии берётся стандартное отклонение задержки. Если успешный замер один, берётся половина его задержки. При оценке по последнему замеру берётся его задержка. В обоих случаях результат умножается на квадратный корень из поправки сервера.',
                'Например, при цели 2 и пороге 150 мс в пул войдут четыре сервера, если у четырёх оценка ниже 150 мс. Без порогов останутся максимум два.',
                'В задаче профиля результат обновляет пул. В пользовательской задаче он доступен для условий и переходов без изменения рабочего пула.',
            ]
        info = ''.join(f'<p class="hint">{title(note)}</p>' for note in notes)
        cards.append(f'<details class="panel task-template"><summary>{title(spec["name"])}</summary>'
                     f'<p class="hint">{title(spec["help"])}</p><dl class="task-template-data"><div>'
                     f'<dt>{title("Входные переменные задачи")}</dt>{inputs}</div><div>'
                     f'<dt>{title("Выходные переменные шаблона")}</dt>{outputs}</div></dl>{info}</details>')
    return ''.join(cards)


def render(channels):
    from configuration_draft import applied
    from provider_priority import scenario_id as profile_scenario_id
    from proxy_manager import read
    from routing_panel import available_main_routes, global_info, main_route_choices, read_settings
    from scenario_panel import list_keys, scenario_name, selection
    from service_routes_panel import read_services
    from vpn_provider_scenario import scenario_name as provider_name

    with applied():
        settings = read_settings()
        scenarios = [(key, scenario_name(settings, key))
                     for key in list_keys(settings, read_services(), *selection(settings))]
        db = read()
        profile_scenarios = [(profile_scenario_id(node), provider_name(node))
                             for node in db['nodes'] if node.get('provider_profile')]
        try:
            choices = available_main_routes(global_info())
        except (OSError, ValueError, HTTPException):
            choices = [DIRECT_CONNECTION]
        routes = list(main_route_choices(choices, db))
    return _render_ui(db, channels, routes, scenarios, profile_scenarios)


def render_profile_editor(db, channels):
    """Reuse the scheduler dialog without querying Mihomo or loading unrelated pages."""
    from vpn_balancers import route_labels

    return _render_ui(db, channels, list(route_labels(db).items()), [], [], embedded=True)


def _render_ui(db, channels, routes, scenarios, profile_scenarios, *, embedded=False):
    from profile_pool_sources import catalog
    from ui_i18n import asset
    from vpn_balancers import profile_groups, profile_cards

    selectable_balancers = {'LOADBALANCE', *db.get('balancers', {})}
    subscriptions = db.get('subscriptions', {})
    members = {sid: set() for sid in subscriptions}
    connections = {DIRECT_CONNECTION, *channels}
    profile_labels = {}
    for node in db['nodes']:
        name, sid = node['proxy']['name'], node.get('subscription')
        connections.add(name)
        if node.get('provider_profile_key') and node.get('source_label'):
            profile_labels[name] = node['source_label']
        if sid in members and not node.get('stale'):
            members[sid].add(name)
    groups = [(sid, sub.get('name') or sid, sorted(members[sid], key=str.casefold))
              for sid, sub in subscriptions.items()]
    connection_names = sorted(connections, key=lambda name: (name != DIRECT_CONNECTION, name.casefold()))
    snapshot = SCHEDULER.snapshot()
    page = asset(Path(__file__).with_suffix('.html'))
    if embedded:
        # Conditions can refer to published outputs. Execution traces are only used by the task list.
        snapshot.pop('latest', None)
        dialog = page.index('<dialog id="scheduler-dialog"')
        page = (page[page.index('<style>'):page.index('</head>')]
                + page[dialog:page.index('</dialog>', dialog) + len('</dialog>')]
                + page[page.index('<script '):page.index('</body>')])
    data = json.dumps({'embedded': embedded, 'templates': TEMPLATES, 'published_outputs': PUBLISHED_OUTPUTS,
                       'profile_groups': profile_groups(db), 'profile_cards': profile_cards(db),
                       'profile_catalog': catalog(db),
                       'vpn_health_task_id': VPN_HEALTH_TASK_ID,
                       'main_routes': routes,
                       'balance_routes': [(key, label) for key, label in routes if key in selectable_balancers],
                       'connections': [(name, profile_labels.get(name, name)) for name in connection_names],
                       'subscription_groups': sorted(groups, key=lambda item: item[1].casefold()),
                       'scenarios': scenarios, 'scenario_conditions': scenarios + profile_scenarios,
                       'snapshot': snapshot}).replace('<', '\\u003c')
    return (page
            .replace('<!-- SCHEDULER_SCRIPT -->', Path(__file__).with_suffix('.js').read_text(encoding='utf-8'))
            .replace('<!-- SCHEDULER_DATA -->', data))
