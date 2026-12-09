import json
import sys
import tempfile
from copy import deepcopy
from pathlib import Path
from threading import Event, Thread
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

from scheduler import Scheduler, VPN_HEALTH_TASK_ID, execute_template, run, validate


def example():
    check = {'id': 'probe', 'template': 'check', 'inputs': {'address': 'https://example.net/',
             'channel': 'vpn-a', 'timeout_seconds': 3, 'retries': 1}, 'conditions': [
                 {'output': 'success', 'op': 'eq', 'value': False, 'next': 'reserve'},
                 {'output': 'time_ms', 'op': 'gt', 'value': 100, 'next': 'slow'},
             ]}
    reserve = {'id': 'reserve', 'template': 'channel', 'inputs': {'channel': 'vpn-b'}}
    slow = {'id': 'slow', 'template': 'scenario', 'inputs': {'scenario': 'outside-ru'}}
    return {'name': 'VPN task', 'interval': 60, 'enabled': False, 'steps': [check, reserve, slow]}


class SchedulerTaskTest(unittest.TestCase):
    def test_subscription_exclusion_triggers_only_below_the_mib_threshold(self):
        task = validate({'name': 'Disable low quota subscription', 'enabled': True, 'interval': 60,
                         'steps': [
                             {'id': 'status', 'template': 'subscription_status',
                              'inputs': {'subscription': 'primary'}, 'conditions': [
                                  {'output': 'remaining_mib', 'op': 'lt', 'value': 512, 'next': 'disable'}]},
                             {'id': 'disable', 'template': 'subscription_state',
                              'inputs': {'subscription': 'primary', 'enabled': False}},
                         ]})
        queue = Mock()
        boundary = 512 * 2**20

        def execute(template, inputs):
            return execute_template(template, inputs, queue, None)

        for remaining_bytes, expected_mib in [(boundary - 1, 511), (boundary, 512), (boundary + 1, 512)]:
            usage = {'upload': 10, 'download': 20, 'total': remaining_bytes + 30, 'expire': 0}
            with (self.subTest(remaining_bytes=remaining_bytes),
                  patch('subscription_tasks.refresh_usage', return_value=(True, usage)),
                  patch('subscription_tasks.set_state', return_value={'success': True}) as change):
                trace = run(task, execute)
                self.assertEqual(trace[0]['output']['remaining_mib'], expected_mib)
                self.assertFalse(trace[0]['output']['limit_reached'])
                if remaining_bytes < boundary:
                    self.assertEqual([item['step'] for item in trace], ['status', 'disable'])
                    change.assert_called_once_with(subscription='primary', enabled=False, queue=queue)
                else:
                    self.assertEqual([item['step'] for item in trace], ['status'])
                    change.assert_not_called()

    def test_subscription_conditions_can_enable_and_disable_selected_subscriptions(self):
        task = validate({'name': 'Renew subscription', 'enabled': False, 'interval': 120,
                         'steps': [
                             {'id': 'status', 'template': 'subscription_status',
                              'inputs': {'subscription': 'primary'}, 'conditions': [
                                  {'output': 'remaining_bytes', 'op': 'lt', 'value': 1024, 'next': 'enable'},
                                  {'output': 'remaining_seconds', 'op': 'le', 'value': 600, 'next': 'enable'}]},
                             {'id': 'enable', 'template': 'subscription_state',
                              'inputs': {'subscription': 'reserve', 'enabled': True}, 'conditions': [
                                  {'output': 'success', 'op': 'eq', 'value': True, 'next': 'disable'}]},
                             {'id': 'disable', 'template': 'subscription_state',
                              'inputs': {'subscription': 'primary', 'enabled': False}},
                         ]})
        queue = Mock()

        def execute(template, inputs):
            return execute_template(template, inputs, queue, None)

        with patch('subscription_tasks.status', return_value={'remaining_bytes': 2000, 'remaining_seconds': 500}), \
                patch('subscription_tasks.set_state', return_value={'success': True}) as change:
            self.assertEqual([result['step'] for result in run(task, execute)], ['status', 'enable', 'disable'])
            self.assertEqual(change.call_args_list, [call(subscription='reserve', enabled=True, queue=queue),
                                                    call(subscription='primary', enabled=False, queue=queue)])
        with patch('subscription_tasks.status', side_effect=ValueError('Provider unavailable')), \
                patch('subscription_tasks.set_state') as change:
            trace = run(task, execute)
            self.assertEqual(trace[0]['output'], {'known': False})
            self.assertEqual(trace[0]['error'], 'Provider unavailable')
            change.assert_not_called()

    def test_subscription_failover_branches_on_ended_and_usable(self):
        switch = {'source_subscription': 'primary', 'target_subscription': 'backup', 'target_route': 'BAL-backup'}
        task = validate({'name': 'Subscription failover', 'enabled': False, 'interval': 120,
                         'steps': [
                             {'id': 'primary', 'template': 'subscription_status',
                              'inputs': {'subscription': 'primary'}, 'conditions': [
                                  {'output': 'ended', 'op': 'eq', 'value': True, 'next': 'backup'}]},
                             {'id': 'backup', 'template': 'subscription_status',
                              'inputs': {'subscription': 'backup'}, 'conditions': [
                                  {'output': 'usable', 'op': 'eq', 'value': True, 'next': 'switch'}]},
                             {'id': 'switch', 'template': 'subscription_switch', 'inputs': switch},
                         ]})
        queue = Mock()

        def execute(template, inputs):
            return execute_template(template, inputs, queue, None)

        with patch('subscription_tasks.status', return_value={'ended': False}) as status, \
                patch('subscription_tasks.switch') as change:
            self.assertEqual([item['step'] for item in run(task, execute)], ['primary'])
            status.assert_called_once_with('primary', queue=queue)
            change.assert_not_called()
        with patch('subscription_tasks.status', side_effect=[{'ended': True}, {'usable': False}]), \
                patch('subscription_tasks.switch') as change:
            self.assertEqual([item['step'] for item in run(task, execute)], ['primary', 'backup'])
            change.assert_not_called()
        with patch('subscription_tasks.status', side_effect=[{'ended': True}, {'usable': True}]), \
                patch('subscription_tasks.switch', return_value=True) as change:
            trace = run(task, execute)
            self.assertEqual([item['step'] for item in trace], ['primary', 'backup', 'switch'])
            self.assertEqual(trace[-1]['output'], {'success': True})
            change.assert_called_once_with(**switch, queue=queue)

    def test_creates_vpn_monitor_once_and_preserves_existing_tasks(self):
        scheduler = Scheduler()
        with tempfile.TemporaryDirectory() as directory:
            file = Path(directory) / 'tasks.json'
            file.write_text(json.dumps({'existing': example()}), encoding='utf-8')
            with patch('scheduler.FILE', file), patch('scheduler.write', Path.write_bytes):
                scheduler.initialize_vpn_health('https://example.net/')
                snapshot = scheduler.snapshot()
                self.assertIn('existing', snapshot['tasks'])
                self.assertIn(VPN_HEALTH_TASK_ID, snapshot['manual'])
                task = snapshot['tasks'][VPN_HEALTH_TASK_ID]
                self.assertEqual(task['interval'], 120)
                self.assertEqual(task['steps'][0]['inputs']['connection_status'], 'active')
                self.assertTrue(task['steps'][0]['inputs']['all_connections'])

                scheduler.published['existing'] = {'unrelated': {'time_ms': 100}}
                scheduler.published[VPN_HEALTH_TASK_ID] = {'DIRECT': {'time_ms': 20}, 'vpn-a': {'time_ms': -1}}
                self.assertEqual(scheduler.vpn_health(), {'DIRECT': 20, 'vpn-a': -1})

                with self.assertRaisesRegex(ValueError, 'нельзя удалить'):
                    scheduler.change({'action': 'delete', 'id': VPN_HEALTH_TASK_ID, 'revision': task['revision']})
                self.assertEqual(scheduler.vpn_health(), {'DIRECT': 20, 'vpn-a': -1})

                file.write_text(json.dumps({'version': 1, 'tasks': {'existing': example()}}), encoding='utf-8')
                self.assertIn(VPN_HEALTH_TASK_ID, scheduler.read())
                restarted = Scheduler()
                restarted.initialize_vpn_health('https://example.net/')
                self.assertEqual(set(restarted.read()), {'existing', VPN_HEALTH_TASK_ID})

    def test_only_allows_check_parameters_and_schedule_edits_to_vpn_monitor(self):
        scheduler = Scheduler()
        with tempfile.TemporaryDirectory() as directory:
            file = Path(directory) / 'tasks.json'
            with patch('scheduler.FILE', file), patch('scheduler.write', Path.write_bytes):
                scheduler.initialize_vpn_health('https://example.net/')
                original = scheduler.read()[VPN_HEALTH_TASK_ID]
                check = original['steps'][0]
                cases = [
                    {'name': 'Different name'},
                    {'steps': [example()['steps'][1]]},
                    {'steps': [check, example()['steps'][1]]},
                    {'steps': [{**check, 'inputs': {**check['inputs'], 'connection_status': 'inactive'}}]},
                    {'steps': [{**check, 'inputs': {**check['inputs'], 'all_connections': False,
                                                   'channels': ['vpn-a']}}]},
                    {'steps': [{**check, 'inputs': {**check['inputs'], 'routes': ['LOADBALANCE']}}]},
                    {'steps': [{**check, 'conditions': [{'output': 'success', 'op': 'eq', 'value': True}]}]},
                ]
                request = {'action': 'save', 'id': VPN_HEALTH_TASK_ID, 'revision': original['revision']}
                for change in cases:
                    with self.subTest(change=change), self.assertRaisesRegex(ValueError, 'фиксированы'):
                        scheduler.change({**request, 'task': {**original, **change}})

                tuned = deepcopy(original)
                tuned.update(interval=45, enabled=False)
                tuned['steps'][0]['inputs'].update(address='https://example.org/', timeout_seconds=2,
                                                  retries=2, max_parallel=1)
                scheduler.change({**request, 'task': tuned})
                self.assertEqual(scheduler.read()[VPN_HEALTH_TASK_ID], {**tuned, 'revision': 2})

                legacy = {**tuned, 'name': 'Legacy name', 'steps': [example()['steps'][1], *tuned['steps']]}
                file.write_text(json.dumps({'version': 1, 'tasks': {VPN_HEALTH_TASK_ID: legacy}}), encoding='utf-8')
                self.assertEqual(scheduler.read()[VPN_HEALTH_TASK_ID], tuned)

    def test_preserves_saved_single_check_and_validates_group_inputs(self):
        task = example()
        inputs = validate(task)['steps'][0]['inputs']
        self.assertEqual(inputs['channels'], ['vpn-a'])
        self.assertEqual(inputs['subscriptions'], [])
        self.assertEqual(inputs['max_parallel'], 3)
        self.assertEqual(inputs['connection_status'], 'all')
        self.assertIs(inputs['all_connections'], False)
        del task['steps'][0]['inputs']['channel']
        for invalid in [{}, {'channels': 'vpn-a'}, {'subscriptions': [5]}, {'routes': ['DIRECT']},
                        {'channels': ['vpn-a'], 'max_parallel': 0},
                        {'channels': ['vpn-a'], 'max_parallel': 31},
                        {'all_connections': 'true'}, {'all_connections': True, 'connection_status': 'unknown'}]:
            candidate = deepcopy(task)
            candidate['steps'][0]['inputs'].update(invalid)
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                validate(candidate)

    def test_executes_all_connections_with_the_current_runtime_inventory(self):
        task = example()
        inputs = task['steps'][0]['inputs']
        del inputs['channel']
        inputs.update(all_connections=True, connection_status='inactive')
        probe = Mock(return_value=10)
        db = {'nodes': [], 'balance_overrides': {'current-off': False, 'deleted': False}}
        with patch('proxy_manager.read', return_value=db):
            step = validate(task)['steps'][0]
            result = execute_template('check', step['inputs'], None, probe, lambda: ['current-on', 'current-off'])
        self.assertEqual(list(result['results']), ['current-off'])

    def test_checks_current_members_of_balancers_with_the_same_parallel_limit(self):
        task = example()
        task['steps'][0]['inputs'].update(channels=['vpn-a'], max_parallel=1,
                                         routes=['BAL-regular', 'LOADBALANCE', 'BAL-empty'])
        inputs = validate(task)['steps'][0]['inputs']
        db = {'nodes': [], 'balancers': {'BAL-regular': {}, 'BAL-empty': {}}}
        proxies = {
            'BAL-regular': {'all': ['BAL-pool', 'BAL-reserve-pool', 'DIRECT']},
            'BAL-pool': {'all': ['BAL-SUB-sub']},
            'BAL-SUB-sub': {'all': ['CHANNEL-vpn-a']},
            'BAL-reserve-pool': {'all': ['CHANNEL-vpn-b']},
            'LOADBALANCE': {'all': ['CHANNEL-vpn-a', 'CHANNEL-vpn-c']},
            'BAL-empty': {'all': ['DIRECT']},
            'CHANNEL-vpn-a': {}, 'CHANNEL-vpn-b': {}, 'CHANNEL-vpn-c': {}, 'DIRECT': {},
        }
        delays = {'vpn-a': -1, 'vpn-b': 55, 'vpn-c': 48}
        probe = Mock(side_effect=lambda name, **_: delays[name])
        with patch('proxy_manager.read', return_value=db), patch('routing_panel.api_json',
                                                                 return_value={'proxies': proxies}) as api:
            result = execute_template('check', inputs, None, probe)
            self.assertEqual(result['results'], {
                'vpn-a': {'success': False, 'time_ms': -1},
                'BAL-regular': {'success': True, 'time_ms': 55},
                'LOADBALANCE': {'success': True, 'time_ms': 48},
                'BAL-empty': {'success': False, 'time_ms': -1},
            })
            self.assertEqual((result['successful_count'], result['failed_count']), (2, 2))
            api.assert_called_once_with('/proxies')
            self.assertCountEqual([row.args[0] for row in probe.call_args_list], ['vpn-a', 'vpn-a', 'vpn-b', 'vpn-c'])
            self.assertTrue(all(row.kwargs['channel_only'] and row.kwargs['expected'] == '200/204'
                                for row in probe.call_args_list))

            proxies['BAL-SUB-sub']['all'] = ['CHANNEL-vpn-c']
            result = execute_template('check', inputs, None, probe)
            self.assertEqual(result['results']['BAL-regular'], {'success': True, 'time_ms': 48})

    def test_branch_uses_group_counts_and_current_subscription_members(self):
        task = example()
        check = task['steps'][0]
        check['inputs'].update(channels=[], subscriptions=['sub'], max_parallel=1)
        check['conditions'] = [{'output': 'successful_count', 'op': 'ge', 'value': 2, 'next': 'reserve'}]
        task = validate(task)
        probe = Mock(return_value=10)
        db = {'nodes': [{'subscription': 'sub', 'proxy': {'name': name}} for name in ['a', 'b']]}
        execute = lambda template, inputs: (execute_template(template, inputs, None, probe)
                                            if template == 'check' else {'success': True})
        with patch('proxy_manager.read', return_value=db):
            self.assertEqual([row['step'] for row in run(task, execute)], ['probe', 'reserve'])
            db['nodes'].pop()
            self.assertEqual([row['step'] for row in run(task, execute)], ['probe'])
            db['nodes'].append({'subscription': 'sub', 'proxy': {'name': 'new-member'}})
            trace = run(task, execute)
            self.assertEqual([row['step'] for row in trace], ['probe', 'reserve'])
            self.assertEqual(set(trace[0]['output']['results']), {'a', 'new-member'})
            db['nodes'].clear()
            result = run(task, execute)[0]['output']
        self.assertEqual((result['success'], result['time_ms'], result['empty_subscriptions_count']), (False, -1, 1))

    def test_uses_the_first_matching_branch_and_passes_step_inputs(self):
        task = validate(example())
        execute = Mock(side_effect=[{'success': False, 'time_ms': 120}, {'success': True}])
        self.assertEqual([row['step'] for row in run(task, execute)], ['probe', 'reserve'])
        self.assertEqual(execute.call_args_list, [call('check', task['steps'][0]['inputs']),
                                                 call('channel', {'route': 'CHANNEL-vpn-b'})])

    def test_uses_numeric_condition_or_fallback(self):
        task = validate(example())
        execute = Mock(side_effect=[{'success': True, 'time_ms': 120}, {'success': True, 'job_id': 9}])
        self.assertEqual([row['step'] for row in run(task, execute)], ['probe', 'slow'])
        self.assertEqual(len(run(task, Mock(return_value={'success': True, 'time_ms': 19}))), 1)

    def test_scenario_step_waits_for_the_queue_result(self):
        from action_queue import ActionQueue

        with tempfile.TemporaryDirectory() as directory:
            queue = ActionQueue(Path(directory) / 'jobs.sqlite3', Mock(), start=False)
            for terminal_status in ('done', 'failed', 'cancelled'):
                with self.subTest(status=terminal_status):
                    def complete_job(_):
                        with queue.db() as db:
                            db.execute("UPDATE jobs SET status=? WHERE status='queued'", (terminal_status,))

                    with (patch('routing_panel.read_settings', return_value={'quick_scenario': 'all'}),
                          patch.object(queue.stop, 'wait', side_effect=complete_job) as wait):
                        result = execute_template('scenario', {'scenario': 'outside-ru'}, queue, None)
                    wait.assert_called_once_with(0.25)
                    self.assertIs(result['success'], terminal_status == 'done')
                    self.assertEqual(queue.history(limit=1)['jobs'][0]['id'], result['job_id'])

    def test_already_active_scenario_succeeds_without_a_queue_job(self):
        from configuration_draft import VIEW

        def settings():
            return {'quick_scenario': 'all' if VIEW.get() is not None else 'outside-ru'}

        queue = Mock()
        token = VIEW.set({'files': {}})
        try:
            with patch('routing_panel.read_settings', side_effect=settings):
                result = execute_template('scenario', {'scenario': 'outside-ru'}, queue, None)
            self.assertEqual(result, {'success': True})
            queue.submit.assert_not_called()
            queue.db.assert_not_called()
        finally:
            VIEW.reset(token)

    def test_reads_applied_scenario_and_branches_on_its_identifier(self):
        from configuration_draft import VIEW

        task = example()
        task['steps'][0] = {'id': 'probe', 'template': 'active_scenario', 'inputs': {}, 'conditions': [
            {'output': 'scenario', 'op': 'eq', 'value': 'blocked', 'next': 'reserve'},
            {'output': 'scenario', 'op': 'ne', 'value': 'all', 'next': 'slow'},
        ]}
        definition = validate(task)
        for scenario, target in [('blocked', 'reserve'), ('all', None), (None, 'slow')]:
            with self.subTest(scenario=scenario):
                def settings():
                    return {'quick_scenario': 'whitelist' if VIEW.get() is not None else scenario}

                token = VIEW.set({'files': {}})
                try:
                    with patch('routing_panel.read_settings', side_effect=settings):
                        result = execute_template('active_scenario', {}, None, None)
                    self.assertIsNotNone(VIEW.get())
                finally:
                    VIEW.reset(token)
                self.assertEqual(result, {'scenario': scenario or 'custom'})
                self.assertEqual(run(definition, Mock(return_value=result))[0]['next'], target or '')
        task['steps'][0]['conditions'][0]['op'] = 'gt'
        with self.assertRaises(ValueError):
            validate(task)

    def test_reads_subscription_instead_of_saved_ordinary_scenario(self):
        node = {'proxy': {'name': 'provider'}, 'provider_profile': {'rules': []}}
        settings = {'main_proxy': 'CHANNEL-provider', 'quick_scenario': 'blocked',
                    'subscription_scenario': 'subscription:provider'}
        with patch('routing_panel.read_settings', return_value=settings), patch('proxy_manager.read', return_value={'nodes': [node]}):
            self.assertEqual(execute_template('active_scenario', {}, None, None), {'scenario': 'subscription:provider'})

    def test_reads_published_results_by_task_and_exact_connection_name(self):
        task = example()
        reference = {'task': 'other-task', 'channel': 'VPN 1.2'}
        condition = {'output': 'success', 'op': 'eq', 'value': False, 'next': 'reserve', 'reference': reference}
        task['steps'][0]['conditions'] = [condition]
        execute = Mock(return_value={'success': True, 'time_ms': 10})
        published = {'other-task': {'VPN 1.2': {'success': False, 'time_ms': -1}}}
        self.assertEqual([row['step'] for row in run(validate(task), execute, published)], ['probe', 'reserve'])
        self.assertEqual([row['step'] for row in run(validate(task), execute, {})], ['probe'])
        grouped = {'other-task': {
            'external': {'VPN 1.2': {'success': False, 'time_ms': -1}},
            'control': {'VPN 1.2': {'success': True, 'time_ms': 20}},
        }}
        condition['reference'] = {**reference, 'step': 'external'}
        self.assertEqual([row['step'] for row in run(validate(task), execute, published_steps=grouped)],
                         ['probe', 'reserve'])
        condition['reference']['step'] = 'control'
        self.assertEqual([row['step'] for row in run(validate(task), execute, published, published_steps=grouped)],
                         ['probe'])
        condition['reference']['step'] = 'missing'
        self.assertEqual([row['step'] for row in run(validate(task), execute, published, published_steps=grouped)],
                         ['probe'])
        condition['reference']['step'] = ''
        with self.assertRaises(ValueError):
            validate(task)
        condition['reference'] = {'task': 'other-task', 'channel': ''}
        with self.assertRaises(ValueError):
            validate(task)

    def test_publishes_all_channels_at_completion_and_replaces_the_previous_run(self):
        scheduler = Scheduler()
        task = example()
        task['steps'][0].update(conditions=[], next='reserve')
        task['steps'][1] = {**deepcopy(task['steps'][0]), 'id': 'reserve', 'next': ''}
        queue = SimpleNamespace(stop=Event())
        entered = Event()
        release = Event()
        old = {'VPN 1.2': {'success': True, 'time_ms': 80}, 'old': {'success': True, 'time_ms': 85}}
        fresh = {'VPN 1.2': {'success': False, 'time_ms': -1}}
        intermediate = {'VPN 1.2': {'success': True, 'time_ms': 10}}
        calls = 0

        def execute(template, inputs, queue, probe, get_channels):
            nonlocal calls
            calls += 1
            if calls == 4:
                entered.set()
                if not release.wait(5):
                    raise TimeoutError('Test did not release final step')
            results = (intermediate, old, intermediate, fresh)[calls - 1]
            return {'success': True, 'results': results}

        def wait_for_result(expected, expected_steps):
            deadline = time.monotonic() + 5
            while time.monotonic() < deadline:
                state = scheduler.snapshot()
                if (state['published'].get(key) == expected and
                        state['published_steps'].get(key) == expected_steps and state['running'] is None):
                    return
                time.sleep(0.01)
            self.fail(f'Unexpected publication: {scheduler.snapshot()}')

        with tempfile.TemporaryDirectory() as directory:
            file = Path(directory) / 'tasks.json'
            with patch('scheduler.FILE', file), patch('scheduler.write', Path.write_bytes), \
                    patch('scheduler.execute_template', side_effect=execute):
                key = scheduler.change({'action': 'save', 'task': task})
                worker = Thread(target=scheduler._loop, args=(queue, None))
                worker.start()
                try:
                    scheduler.change({'action': 'run', 'id': key})
                    initial_steps = {'probe': intermediate, 'reserve': old}
                    wait_for_result({'old': old['old']}, initial_steps)
                    scheduler.change({'action': 'run', 'id': key})
                    self.assertTrue(entered.wait(5))
                    snapshot = scheduler.snapshot()
                    self.assertEqual(snapshot['published'][key], {'old': old['old']})
                    self.assertEqual(snapshot['published_steps'][key], initial_steps)
                    release.set()
                    wait_for_result({}, {'probe': intermediate, 'reserve': fresh})
                    scheduler.change({'action': 'delete', 'id': key, 'revision': 1})
                    snapshot = scheduler.snapshot()
                    self.assertEqual(snapshot['published'], {})
                    self.assertEqual(snapshot['published_steps'], {})
                finally:
                    release.set()
                    queue.stop.set()
                    scheduler.wake.set()
                    worker.join(5)

    def test_edit_clears_previous_results_and_prevents_publication_from_running_revision(self):
        scheduler = Scheduler()
        task = example()
        queue = SimpleNamespace(stop=Event())
        entered = Event()
        release = Event()
        results = {'vpn-a': {'success': True, 'time_ms': 10}}

        def execute(template, inputs, queue, probe, get_channels):
            entered.set()
            if not release.wait(5):
                raise TimeoutError('Test did not release running step')
            return {'success': True, 'results': results}

        with tempfile.TemporaryDirectory() as directory:
            file = Path(directory) / 'tasks.json'
            with patch('scheduler.FILE', file), patch('scheduler.write', Path.write_bytes), \
                    patch('scheduler.execute_template', side_effect=execute):
                key = scheduler.change({'action': 'save', 'task': task})
                scheduler.latest[key] = {'finished': 1, 'steps': []}
                scheduler.published[key] = results
                scheduler.published_steps[key] = {'probe': results}
                scheduler.change({'action': 'run', 'id': key})
                worker = Thread(target=scheduler._loop, args=(queue, None))
                worker.start()
                try:
                    self.assertTrue(entered.wait(5))
                    task['steps'][0]['inputs']['address'] = 'https://other.example.net/'
                    scheduler.change({'action': 'save', 'id': key, 'revision': 1, 'task': task})
                    snapshot = scheduler.snapshot()
                    self.assertEqual(snapshot['running'], key)
                    for field in ('latest', 'published', 'published_steps'):
                        self.assertNotIn(key, snapshot[field])
                finally:
                    queue.stop.set()
                    release.set()
                    scheduler.wake.set()
                    worker.join(5)
                self.assertFalse(worker.is_alive())
                snapshot = scheduler.snapshot()
                self.assertIsNone(snapshot['running'])
                for field in ('latest', 'published', 'published_steps'):
                    self.assertNotIn(key, snapshot[field])

    def test_failed_step_can_take_the_failure_branch(self):
        task = validate(example())
        trace = run(task, Mock(side_effect=[TimeoutError('timed out'), {'success': True}]))
        self.assertEqual(trace[0]['output'], {'success': False, 'time_ms': -1})
        self.assertEqual(trace[1]['step'], 'reserve')

    def test_rejects_bad_transitions_and_conditions(self):
        for edits in [{'next': 'missing'}, {'next': 'probe'}, {'conditions': [
                {'output': 'success', 'op': 'gt', 'value': True, 'next': 'reserve'}]}]:
            task = deepcopy(example())
            task['steps'][0].update(edits)
            with self.subTest(edits=edits), self.assertRaises(ValueError):
                validate(task)

    def test_saves_and_schedules_manual_runs_with_revision_checks(self):
        scheduler = Scheduler()
        with tempfile.TemporaryDirectory() as directory:
            file = Path(directory) / 'tasks.json'
            with patch('scheduler.FILE', file), patch('scheduler.write', Path.write_bytes):
                key = scheduler.change({'action': 'save', 'task': example()})
                self.assertEqual(json.loads(file.read_bytes())['tasks'][key]['revision'], 1)
                scheduler.change({'action': 'run', 'id': key})
                self.assertEqual(scheduler.snapshot()['manual'], [key])
                with self.assertRaises(ValueError):
                    scheduler.change({'action': 'delete', 'id': key, 'revision': 0})
                scheduler.change({'action': 'delete', 'id': key, 'revision': 1})
                self.assertEqual(scheduler.snapshot()['tasks'], {})
                self.assertEqual(scheduler.snapshot()['manual'], [])

    def test_toggles_the_schedule_without_replacing_definition_or_results(self):
        scheduler = Scheduler()
        with tempfile.TemporaryDirectory() as directory:
            file = Path(directory) / 'tasks.json'
            with patch('scheduler.FILE', file), patch('scheduler.write', Path.write_bytes):
                key = scheduler.change({'action': 'save', 'task': {**example(), 'enabled': True}})
                definition = scheduler.snapshot()['tasks'][key]
                scheduler.due[key] = time.monotonic() + 10
                scheduler.published[key] = {'vpn-a': {'time_ms': 10}}
                request = {'action': 'set_enabled', 'id': key, 'revision': 1, 'enabled': False}
                scheduler.change(request)
                state = scheduler.snapshot()
                self.assertEqual(state['tasks'][key], {**definition, 'revision': 2, 'enabled': False})
                self.assertEqual(state['published'][key], {'vpn-a': {'time_ms': 10}})
                self.assertNotIn(key, scheduler.due)
                with self.assertRaises(ValueError):
                    scheduler.change({**request, 'enabled': True})
                scheduler.change({**request, 'revision': 2, 'enabled': True})
                self.assertTrue(Scheduler().read()[key]['enabled'])
