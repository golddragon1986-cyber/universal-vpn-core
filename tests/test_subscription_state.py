from contextlib import contextmanager
from copy import deepcopy
from pathlib import Path
import sys
from threading import Lock
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import proxy_manager
import subscription_automation
import subscription_tasks


SETTINGS = {'enabled': True, 'refresh': 60, 'target': 3}


class SubscriptionStateTests(unittest.TestCase):
    @contextmanager
    def panel(self, *, draft=False):
        state = {'subscriptions': {'chosen': {'automation': SETTINGS}, 'other': {}},
                 'nodes': [
                     {'proxy': {'name': 'First server'}, 'subscription': 'chosen', 'balance': True},
                     {'proxy': {'name': 'Second server'}, 'subscription': 'chosen', 'balance': False},
                     {'proxy': {'name': 'Old server'}, 'subscription': 'chosen', 'balance': True, 'stale': True},
                     {'proxy': {'name': 'Candidate'}, 'subscription': 'chosen', 'balance': False,
                      'replacement_for': 'Old server'},
                     {'proxy': {'name': 'Other server'}, 'subscription': 'other', 'balance': True},
                 ], 'balance_overrides': {'Second server': True}}
        applied = set()

        def persist(updated):
            state.clear()
            state.update(deepcopy(updated))

        def rebuild():
            applied.clear()
            overrides = state.get('balance_overrides', {})
            for node in state['nodes']:
                name = node['proxy']['name']
                if overrides.get(name, node['balance']):
                    applied.add('CHANNEL-' + name.replace(' ', '-'))

        rebuild()
        queue = SimpleNamespace(mutation_lock=Lock())
        with (patch.object(proxy_manager, 'read', side_effect=lambda: deepcopy(state)),
              patch.object(proxy_manager, 'save', side_effect=persist) as save,
              patch.object(proxy_manager, 'put', side_effect=lambda _, data: persist(data)) as put,
              patch.object(proxy_manager, 'sync', side_effect=rebuild) as sync,
              patch('routing_panel.api_json', side_effect=lambda path: {'all': list(applied)}) as api,
              patch('configuration_draft.status', return_value={'pending': draft})):
            yield SimpleNamespace(state=state, applied=applied, queue=queue, put=put, save=save, sync=sync, api=api)

    def test_enable_disable_uses_existing_bulk_balance_and_preserves_autobalance_settings(self):
        with self.panel() as panel:
            self.assertEqual(subscription_tasks.set_state('chosen', False, queue=panel.queue), {'success': True})
            self.assertEqual(panel.applied, {'CHANNEL-Other-server'})
            self.assertEqual(panel.state['subscriptions']['chosen'], {'automation': SETTINGS, 'balance_paused': True})
            panel.sync.assert_called_once_with()
            panel.api.assert_called_once_with('/proxies/LOADBALANCE')
            self.assertEqual(subscription_tasks.set_state('chosen', False, queue=panel.queue), {'success': True})
            panel.sync.assert_called_once_with()
            self.assertEqual(subscription_tasks.set_state('chosen', True, queue=panel.queue), {'success': True})
            self.assertEqual(panel.state['subscriptions']['chosen'], {'automation': SETTINGS})
            self.assertEqual(panel.applied, {'CHANNEL-First-server', 'CHANNEL-Second-server', 'CHANNEL-Other-server'})
            self.assertEqual(panel.sync.call_count, 2)

    def test_failed_runtime_confirmation_restores_nodes_and_pause_flag(self):
        with self.panel() as panel:
            before = deepcopy(panel.state)
            panel.api.side_effect = None
            panel.api.return_value = {'all': ['CHANNEL-First-server']}
            with self.assertRaisesRegex(ValueError, 'не подтвердил'):
                subscription_tasks.set_state('chosen', False, queue=panel.queue)
            self.assertEqual(panel.state, before)
            self.assertEqual(panel.sync.call_count, 2)

    def test_draft_blocks_a_change_and_empty_subscription_cannot_be_enabled(self):
        with self.panel(draft=True) as panel:
            with self.assertRaisesRegex(ValueError, 'черновика'):
                subscription_tasks.set_state('chosen', False, queue=panel.queue)
            panel.save.assert_not_called()
        with self.panel() as panel:
            panel.state['nodes'] = [node for node in panel.state['nodes'] if node['subscription'] == 'other']
            with self.assertRaisesRegex(ValueError, 'нет серверов'):
                subscription_tasks.set_state('chosen', True, queue=panel.queue)
            self.assertEqual(subscription_tasks.set_state('chosen', False, queue=panel.queue), {'success': True})
            panel.put.assert_called_once()
            panel.sync.assert_not_called()

    def test_paused_subscription_does_not_run_or_queue_automatic_balance(self):
        with self.panel() as panel:
            subscription_tasks.set_state('chosen', False, queue=panel.queue)
            panel.sync.reset_mock()
            task = {'subscription': 'chosen', 'settings': SETTINGS, 'operation': 'balance'}
            self.assertIn('приостановлена', subscription_automation.apply(task))
            panel.sync.assert_not_called()
            queue = Mock()
            queue.stop.is_set.side_effect = [False, True]
            with (patch('subscription_automation.refresh_due', return_value=False),
                  patch('subscription_automation.check') as check):
                subscription_automation.watch(queue)
            check.assert_not_called()
            queue.submit.assert_not_called()
