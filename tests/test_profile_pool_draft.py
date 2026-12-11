from copy import deepcopy
from io import BytesIO
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch
from urllib.parse import urlencode

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import configuration_draft as draft
import manage_ru_blocked as panel
import proxy_manager
import scheduler
import vpn_balancers
import vpn_profile_runtime
import vpn_provider_scenario


class ProfilePoolDraftTests(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (root / 'rules').mkdir()
        self.enterContext(patch.object(draft, 'ROOT', root))
        self.enterContext(patch('durable_io.write', side_effect=Path.write_bytes))
        self.enterContext(patch('route_batch.snapshot', return_value=[]))
        self.routes = self.enterContext(patch('route_batch.apply'))
        self.put = self.enterContext(patch.object(proxy_manager, 'put'))
        self.queue = self.enterContext(patch.object(panel, 'QUEUE'))
        model = {
            'policy': {
                'balancer_tag': 'group', 'candidate_tags': ['a', 'b'], 'observe_tags': ['a', 'b'],
                'expected': 1, 'fallback_tag': 'a',
                'probe': {'url': 'https://probe.test/secret?token=hidden', 'interval_seconds': 60,
                          'sampling': 3, 'timeout_seconds': 5, 'mode': 'burst'},
            },
            'proxies': {tag: {'type': 'vless', 'name': 'PROFILE-OUT-' + tag} for tag in ('a', 'b')},
            'rules': ['MATCH,PROFILE-POOL'], 'default_target': 'PROFILE-POOL',
        }
        self.db = {
            'subscriptions': {'sub': {'name': 'Test', 'provider_profiles': [{'route': 'example'}]}},
            'nodes': [{'subscription': 'sub', 'source_label': 'Example', 'provider_profile_key': 'key',
                       'proxy': {'name': 'example', 'port': 18601}, 'provider_profile': model}],
        }
        self.enterContext(patch.object(proxy_manager, 'read', side_effect=lambda: deepcopy(self.db)))

    def request(self, path='/api/scheduler/profile?id=pool-example', data=None, status=200):
        handler = object.__new__(panel.Handler)
        handler.path, handler.headers, handler.send_json = path, {}, Mock()
        if data is None:
            handler.do_GET()
        else:
            body = urlencode(data).encode()
            handler.rfile = BytesIO(body)
            handler.headers['Content-Length'] = str(len(body))
            handler.do_POST()
            self.queue.submit.assert_not_called()
        handler.send_json.assert_called_once()
        response, *codes = handler.send_json.call_args.args
        self.assertEqual(codes or [200], [status], response)
        return response

    def edit(self, settings, *, reset=False):
        form = {key: settings[key] for key in ('id', 'group', 'baseline')}
        form['action'] = 'profile_pool_settings'
        if reset:
            form['reset'] = '1'
        else:
            form['payload'] = json.dumps({**settings['values'], 'expected': 2, 'interval': 45})
        return self.request('/api/actions/queue', form)

    def mixed_editor(self):
        extra = deepcopy(self.db['nodes'][0])
        extra.update(source_label='Riga', provider_profile_key='key-2', proxy={'name': 'riga', 'port': 18603})
        extra['provider_profile']['policy']['balancer_tag'] = 'country'
        for tag, proxy in extra['provider_profile']['proxies'].items():
            proxy.update(server=tag + '.riga.test', uuid='foreign-secret', port=443)
        self.db['subscriptions']['sub']['provider_profiles'].append({'route': 'riga'})
        self.db['nodes'].extend([extra, {'proxy': {'type': 'vless', 'server': 'standalone.test',
                                                 'name': 'FR', 'uuid': 'fr-secret', 'port': 443}}])
        current = self.request()
        self.assertNotIn('secret', str(current))
        groups = current['catalog']['groups']
        own, foreign = groups[:2]
        self.assertEqual(current['sources'], [own['key']])
        individual = next(item for item in current['catalog']['servers'] if item['name'] == 'FR')
        return current, foreign, individual

    def source_form(self, current, sources, **values):
        return {'action': 'profile_pool_settings', 'id': current['id'], 'baseline': current['baseline'],
                'group': current['group'], 'sources': json.dumps(sources), 'flow': json.dumps(current['flow']),
                'payload': json.dumps({**current['values'], **values})}

    def test_inactive_profile_card_and_mixed_pool_stage_resolve_and_reset(self):
        current, foreign, individual = self.mixed_editor()
        cards = vpn_balancers.profile_cards(self.db)
        self.assertEqual([item['id'] for item in cards], ['pool-example', 'pool-riga'])
        self.assertNotIn('secret', str(cards))
        self.assertEqual(current['values']['parallel'], 4)
        sources = [*current['sources'], foreign['key'], individual['key']]
        members = ['a', 'b', *foreign['members'], individual['tag']]
        weights = {'a': 2, foreign['members'][0]: 1.5, individual['tag']: 3}
        form = self.source_form(current, sources, expected=4, parallel=2, costs=weights, fallback=individual['tag'])
        self.request('/api/actions/queue', form)
        staged = self.request()
        self.assertEqual(staged['sources'], sources)
        self.assertEqual(staged['members'], members)
        self.assertEqual(staged['values']['costs'], weights)
        self.assertEqual(staged['values']['parallel'], 2)
        self.assertEqual(staged['values']['address'], proxy_manager.TEST)
        with draft.preview():
            changes = draft.VIEW.get()['scenario_changes']['profile_pools']
            self.assertNotIn('secret', str(changes))
            db = deepcopy(self.db)
            node, = vpn_balancers.apply_profile_settings(db, changes)
        for build in (vpn_profile_runtime.profile_model, vpn_profile_runtime.connection_model):
            model = build(node, db=db)
            policy = model['policy']
            self.assertEqual(policy['candidate_tags'], members)
            self.assertEqual(policy['observe_tags'], members)
            self.assertEqual(policy['cost_by_tag'], weights)
            self.assertEqual(policy['probe']['parallel'], 2)
            self.assertEqual(policy['probe']['url'], proxy_manager.TEST)
            self.assertEqual(policy['fallback_tag'], individual['tag'])
            self.assertEqual(vpn_profile_runtime._pool(model, ())['proxies'][0]['server'], 'standalone.test')
            self.assertEqual(len({entry['name'] for entry in model['proxies'].values()}), 5)
            raw = vpn_profile_runtime._selection_task('example', policy, members, 3)
            checked = scheduler.validate(raw, profile_pool=True)
            self.assertEqual(checked['steps'][0]['inputs']['sources'], sources)
            self.assertNotIn('secret', str(raw))
        self.assertEqual(node['provider_profile'], self.db['nodes'][0]['provider_profile'])
        self.assertEqual(db['nodes'][1:], self.db['nodes'][1:])
        self.assertFalse(self.edit(staged, reset=True)['pending'])
        self.assertEqual(self.request()['members'], ['a', 'b'])
        self.put.assert_not_called()

    def test_external_change_invalidates_draft_and_missing_live_source_fails_closed(self):
        current, foreign, individual = self.mixed_editor()
        form = self.source_form(current, [foreign['key'], individual['key']], fallback='')
        self.request('/api/actions/queue', form)
        with draft.preview():
            changes = draft.VIEW.get()['scenario_changes']['profile_pools']
            node, = vpn_balancers.apply_profile_settings(deepcopy(self.db), changes)
        self.db['nodes'][-1]['proxy']['server'] = 'changed.test'
        self.assertTrue(self.request()['conflict'])
        with self.assertRaises(ValueError):
            draft.apply()
        self.put.assert_not_called()
        self.db['nodes'].pop()
        model = vpn_profile_runtime.connection_model(node, db=self.db)
        self.assertEqual(model['policy']['candidate_tags'], [])
        self.assertEqual(vpn_profile_runtime._pool(model, ())['proxies'][0]['type'], 'reject')

    def test_source_and_parallel_validation_reject_invalid_submissions(self):
        current, foreign, individual = self.mixed_editor()
        for keys, values in [([], {}), (['unknown'], {}), ([{}], {}), (None, {}),
                             ([foreign['key']], {'fallback': 'a'}),
                             ([individual['key']], {'costs': {'a': 1}, 'fallback': ''}),
                             (current['sources'], {'parallel': 0}), (current['sources'], {'parallel': 17}),
                             (current['sources'], {'parallel': True})]:
            with self.subTest(keys=keys, values=values):
                form = self.source_form(current, keys, **values)
                self.request('/api/actions/queue', form, status=400)
                self.assertFalse(draft.status()['pending'])

    def test_select_group_without_overrides_and_inherit_public_address(self):
        model = self.db['nodes'][0]['provider_profile']
        policy = deepcopy(model['policy'])
        policy.update(balancer_tag='west', candidate_tags=['b'], observe_tags=['b'], fallback_tag='b')
        policy['probe']['url'] = 'https://www.google.com/generate_204'
        model['pool_groups'] = {'west': {'policy': policy}}
        original = self.request()
        self.assertNotIn('secret', str(original))
        main, west = original['groups']
        self.assertEqual(main['defaults']['address'], '')
        self.assertEqual(west['defaults']['address'], policy['probe']['url'])
        self.request('/api/actions/queue', {
            'action': 'profile_pool_settings', 'id': original['id'], 'baseline': original['baseline'],
            'group': west['group'], 'payload': json.dumps(west['defaults']), 'flow': json.dumps(original['flow']),
        })
        staged = self.request()
        self.assertEqual((staged['group'], staged['members']), ('west', ['b']))
        with draft.preview():
            entries = draft.VIEW.get()['scenario_changes']['profile_pools']
            node, = vpn_balancers.apply_profile_settings(deepcopy(self.db), entries)
        self.assertEqual(node['provider_pool_settings'], {'group': 'west', 'values': {}})
        node['provider_profile']['pool_groups']['west']['policy']['probe']['url'] = 'https://new.test/ping'
        self.assertEqual(vpn_profile_runtime.connection_model(node)['policy']['probe']['url'], 'https://new.test/ping')
        self.edit(staged, reset=True)
        self.assertEqual(self.request()['group'], 'group')
        self.put.assert_not_called()

    def test_automatic_task_uses_the_same_conditions_and_transition_validation(self):
        original = self.request()
        flow = original['flow']
        flow[0]['conditions'] = [{'output': 'successful_count', 'op': 'eq', 'value': 0, 'next': ''}]
        form = {'action': 'profile_pool_settings', 'id': original['id'], 'baseline': original['baseline'],
                'group': 'group', 'payload': json.dumps(original['values']), 'flow': json.dumps(flow)}
        invalid = deepcopy(flow)
        invalid[0]['conditions'][0]['next'] = 'probe'
        self.request('/api/actions/queue', {**form, 'flow': json.dumps(invalid)}, status=400)
        self.request('/api/actions/queue', {**form, 'group': 'missing'}, status=400)
        self.assertFalse(draft.status()['pending'])
        self.request('/api/actions/queue', form)
        self.assertEqual(self.request()['flow'], flow)
        with draft.preview():
            entries = draft.VIEW.get()['scenario_changes']['profile_pools']
            node, = vpn_balancers.apply_profile_settings(deepcopy(self.db), entries)
        policy = vpn_profile_runtime.connection_model(node)['policy']
        task = vpn_profile_runtime._selection_task('example', policy, ['a', 'b'], 3)
        self.assertEqual(len(scheduler.run(task, lambda *_: {'successful_count': 0})), 1)
        self.assertEqual(len(scheduler.run(task, lambda *_: {'successful_count': 1})), 2)
        self.assertNotIn('secret', str(task))
        self.put.assert_not_called()

    def test_user_task_saves_typed_step_bindings_and_rejects_foreign_members(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(patch.object(scheduler, 'FILE', root / 'tasks.json'))
        self.enterContext(patch.object(scheduler, 'write', side_effect=Path.write_bytes))
        self.db['nodes'][0]['provider_profile']['policy']['probe']['url'] = 'https://probe.test/health'
        engine = scheduler.Scheduler()
        settings = self.request()
        steps = scheduler.profile_steps(settings['group'], settings['values'])
        steps[0]['inputs']['profile'] = settings['id']
        task = {'name': 'Check pool', 'interval': 60, 'enabled': False, 'steps': steps}
        key = engine.change({'action': 'save', 'task': task})
        saved = engine.read()[key]
        self.assertEqual(saved['steps'][0]['inputs']['address'], '')
        self.assertEqual(saved['steps'][1]['inputs']['probe_step'], 'probe')
        for field, value in [('costs', {'foreign': 1}), ('probe_step', 'missing'), ('expected', 3)]:
            with self.subTest(field), self.assertRaises(ValueError):
                invalid = deepcopy(task)
                invalid['steps'][1]['inputs'][field] = value
                engine.change({'action': 'save', 'task': invalid})
        self.db['nodes'].clear()
        self.assertEqual(engine.read()[key], saved)
        with self.assertRaises(ValueError):
            engine.change({'action': 'save', 'task': task})

    def test_api_preview_is_draft_only_and_reset_clears_the_override(self):
        settings = self.request()
        self.assertTrue(settings['ok'])
        self.assertNotIn('secret', str(settings))
        self.assertEqual(settings['host'], 'probe.test')
        response = self.edit(settings)
        self.assertEqual(response['sections'], ['balancers'])
        self.assertNotIn('job_id', response)
        staged = self.request()
        self.assertTrue(staged['pending'])
        self.assertEqual(staged['values']['expected'], 2)
        self.assertEqual(staged['defaults']['expected'], 1)
        self.assertFalse(self.edit(staged, reset=True)['pending'])
        self.assertEqual(self.request()['values'], settings['values'])
        self.put.assert_not_called()
        self.routes.assert_not_called()

    def test_unknown_profile_returns_a_json_error(self):
        result = self.request('/api/scheduler/profile?id=pool-missing', status=400)
        self.assertFalse(result['ok'])
        self.assertTrue(result['message'])

    def test_pool_only_applies_and_restores_the_original_subscription_policy(self):
        def finish(data, report, committed, job_id, **kwargs):
            self.db = self.put.call_args.args[1]
            committed(lambda: None)

        self.routes.side_effect = finish
        initial = self.request()
        with patch('vpn_profile_runtime._validate_profile_model') as validate:
            self.edit(initial)
            draft.apply()
            policy = validate.call_args.args[0]['policy']
            self.assertEqual((policy['expected'], policy['probe']['interval_seconds']), (2, 45))
            applied = self.request()
            self.assertTrue(applied['custom'])
            self.assertFalse(applied['pending'])
            self.assertTrue(self.edit(applied, reset=True)['pending'])
            draft.apply()
            self.assertEqual(validate.call_count, 2)
            self.assertNotIn('provider_pool_settings', self.db['nodes'][0])
            self.assertEqual(self.request()['values'], initial['values'])

    def test_policy_and_strategy_use_a_single_connection_validation(self):
        self.edit(self.request())
        draft.stage('action=balancer_strategy&balancer=example&strategy=fallback', panel.execute_queued_action)
        self.assertEqual(draft.status()['sections'], ['balancers'])
        with patch('vpn_profile_runtime.validate_connection_models') as transport, \
                patch('vpn_profile_runtime.validate_scenario_models') as scenario:
            draft.apply()
            scenario.assert_not_called()
            transport.assert_called_once()
            node, = transport.call_args.args[0]
            self.assertEqual(node['provider_balance_strategy'], 'fallback')
            self.assertEqual(node['provider_pool_settings']['values'], {'interval': 45, 'expected': 2})
            self.assertEqual(node['provider_profile'], self.db['nodes'][0]['provider_profile'])
        self.put.assert_called_once()
        self.assertEqual(self.put.call_args.args[1]['nodes'], [node])
        self.routes.assert_called_once()

    def test_policy_with_a_scenario_uses_the_final_profile_once(self):
        self.edit(self.request())
        state = vpn_provider_scenario.editor_state(self.db['nodes'][0])
        draft.stage(urlencode({'action': 'subscription_scenario_save', 'channel': 'example',
                               'payload': json.dumps({**state, 'name': 'Custom'})}), panel.execute_queued_action)
        with patch('vpn_profile_runtime.validate_connection_models') as transport, \
                patch('vpn_profile_runtime.validate_scenario_models') as scenario:
            draft.apply()
            transport.assert_not_called()
            scenario.assert_called_once()
            node, = scenario.call_args.args[0]
            self.assertEqual(node['provider_scenario']['name'], 'Custom')
            self.assertEqual(node['provider_pool_settings']['values']['expected'], 2)
        self.put.assert_called_once()

    def test_updated_subscription_keeps_the_draft_and_does_not_write(self):
        self.edit(self.request())
        self.db['nodes'][0]['provider_profile']['policy']['balancer_tag'] = 'different-group'
        with self.assertRaises(ValueError):
            draft.apply()
        self.routes.assert_not_called()
        self.put.assert_not_called()
        self.assertEqual(draft.status()['sections'], ['balancers'])
        fresh = self.request()
        self.assertTrue(fresh['conflict'])
        self.assertEqual(fresh['group'], 'different-group')
        self.assertEqual(fresh['values']['interval'], 60)
        self.edit(fresh)
        self.assertFalse(self.request()['conflict'])
        self.assertEqual(self.request()['values']['interval'], 45)

    def test_an_old_editor_cannot_replace_a_newer_draft(self):
        first = self.request()
        self.edit(first)
        response = self.request('/api/actions/queue', {
            'action': 'profile_pool_settings', 'id': first['id'], 'group': first['group'],
            'baseline': first['baseline'], 'reset': '1',
        }, status=400)
        self.assertFalse(response['ok'])
        self.assertEqual(self.request()['values']['interval'], 45)
