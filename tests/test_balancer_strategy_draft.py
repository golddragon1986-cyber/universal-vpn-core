import io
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
import scenario_side_draft as side_draft
import vpn_provider_scenario


FORM = 'action=balancer_strategy&balancer=LOADBALANCE&strategy=fallback'


def provider_db():
    return {
        'subscriptions': {'sub': {'provider_profiles': [{'route': 'example'}]}},
        'nodes': [{
            'subscription': 'sub', 'source_label': 'Example', 'provider_profile_key': 'key',
            'proxy': {'name': 'example', 'port': 18601},
            'provider_profile': {
                'policy': {'balancer_tag': 'pool', 'candidate_tags': ['a', 'b']},
                'proxies': {tag: {'name': 'PROFILE-OUT-' + tag} for tag in ('a', 'b')},
                'rules': ['MATCH,PROFILE-POOL'], 'default_target': 'PROFILE-POOL',
            },
        }],
    }


class BalancerStrategyDraftTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.enterContext(patch.object(draft, 'ROOT', Path(temporary.name)))
        (draft.ROOT / 'rules').mkdir()
        self.enterContext(patch('durable_io.write', side_effect=Path.write_bytes))
        self.enterContext(patch('route_batch.snapshot', return_value=[]))
        self.routes = self.enterContext(patch('route_batch.apply'))
        self.read = self.enterContext(patch.object(proxy_manager, 'read', return_value={'nodes': []}))
        self.put = self.enterContext(patch.object(proxy_manager, 'put'))

    def test_strategy_form_stages_without_a_job_and_can_be_discarded(self):
        self.assertFalse(draft.staged_action('balancer_change'))
        for path in ('/api/actions/queue', '/action'):
            handler = object.__new__(panel.Handler)
            body = FORM.encode()
            handler.path, handler.rfile = path, io.BytesIO(body)
            handler.headers = {'Content-Length': str(len(body))}
            handler.redirect_message, handler.send_json = Mock(), Mock()
            with patch.object(panel, 'QUEUE') as queue:
                handler.do_POST()
                queue.submit.assert_not_called()
            if path == '/action':
                self.assertEqual(handler.redirect_message.call_args.args[1], 'balancers')
            else:
                result = handler.send_json.call_args.args[0]
                self.assertEqual(result['sections'], ['balancers'])
                self.assertNotIn('job_id', result)
            self.assertIsNone(side_draft.get('balancers', 'LOADBALANCE'))
            with draft.preview():
                self.assertEqual(side_draft.get('balancers', 'LOADBALANCE')['strategy'], 'fallback')
            self.assertFalse(draft.discard()['pending'])
            self.put.assert_not_called()

    def test_shared_pool_writes_the_current_db_without_any_profile_change(self):
        draft.stage(FORM, panel.execute_queued_action)
        self.read.return_value = {'nodes': [], 'balance_overrides': {'added-after-save': True}}

        def finish_batch(data, report, committed, job_id, **kwargs):
            committed(lambda: None)

        self.routes.side_effect = finish_batch
        with patch('vpn_profile_runtime._validate_profile_model') as validate:
            draft.apply()
            validate.assert_not_called()
        self.put.assert_called_once_with(proxy_manager.DB, {
            'nodes': [], 'balance_overrides': {'added-after-save': True}, 'loadbalance_strategy': 'fallback',
        })
        self.routes.assert_called_once()
        self.assertFalse(draft.status()['pending'])

    def test_combined_scenario_and_strategy_validate_once_before_writing(self):
        self.read.side_effect = provider_db
        draft.stage(FORM.replace('LOADBALANCE', 'example'), panel.execute_queued_action)
        state = vpn_provider_scenario.editor_state(provider_db()['nodes'][0])
        payload = json.dumps({**state, 'name': 'Custom name'})
        draft.stage(urlencode({'action': 'subscription_scenario_save', 'channel': 'example', 'payload': payload}),
                    panel.execute_queued_action)
        with patch('vpn_profile_runtime.validate_scenario_models') as validate, \
                patch('vpn_profile_runtime.validate_connection_models') as validate_transport:
            draft.apply()
            validate.assert_called_once()
            node, = validate.call_args.args[0]
            self.assertEqual(node['provider_scenario']['name'], 'Custom name')
            self.assertEqual(node['provider_balance_strategy'], 'fallback')
            validate_transport.assert_not_called()
        self.put.assert_called_once()

    def test_strategy_validation_failure_keeps_the_draft(self):
        self.read.side_effect = provider_db
        draft.stage(FORM.replace('LOADBALANCE', 'example'), panel.execute_queued_action)
        with patch('vpn_profile_runtime._validate_profile_model', side_effect=ValueError('bad mode')):
            with self.assertRaisesRegex(ValueError, 'bad mode'):
                draft.apply()
        self.put.assert_not_called()
        self.routes.assert_not_called()
        self.assertEqual(draft.status()['sections'], ['balancers'])

    def test_strategy_only_avoids_fetching_scenario_geodata(self):
        self.read.side_effect = provider_db
        draft.stage(FORM.replace('LOADBALANCE', 'example'), panel.execute_queued_action)
        with patch('vpn_profile_runtime.profile_model') as scenario, \
                patch('vpn_profile_runtime._validate_profile_model') as validate:
            draft.apply()
            scenario.assert_not_called()
            validate.assert_called_once()
            self.assertEqual(validate.call_args.args[0]['balance_strategy'], 'fallback')
