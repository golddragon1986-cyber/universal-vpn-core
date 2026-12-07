import sys
import unittest
from pathlib import Path
from threading import Lock
from types import SimpleNamespace
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import subscription_tasks


NOW = 1735689600
FRESH = '2025-01-01 00:00 UTC'
SOURCE = {'usage_updated': FRESH, 'usage': {'upload': 30, 'download': 70, 'total': 100, 'expire': NOW + 60}}
RESERVE = {'usage_updated': FRESH, 'usage': {'upload': 15, 'download': 25, 'total': 80, 'expire': 0}}
PRIMARY_ROUTE = 'BAL-primary'
RESERVE_ROUTE = 'BAL-reserve'
PRIMARY_CHANNEL = 'CHANNEL-Primary-node'
RESERVE_CHANNEL = 'CHANNEL-Reserve-node'


def fixture():
    db = {
        'subscriptions': {'primary': SOURCE, 'reserve': RESERVE},
        'nodes': [
            {'proxy': {'name': 'Primary / node'}, 'subscription': 'primary'},
            {'proxy': {'name': 'Reserve node'}, 'subscription': 'reserve'},
        ],
        'balancers': {
            PRIMARY_ROUTE: {'name': 'Primary balancer', 'members': ['sub:primary'], 'failure': 'DIRECT'},
            RESERVE_ROUTE: {'name': 'Reserve balancer', 'members': ['sub:reserve'], 'failure': 'REJECT'},
        },
    }
    selector = {'now': PRIMARY_ROUTE, 'all': [PRIMARY_ROUTE, RESERVE_ROUTE, PRIMARY_CHANNEL, RESERVE_CHANNEL,
                                             'LOADBALANCE', 'DIRECT']}
    proxies = {
        PRIMARY_ROUTE: {'all': ['BAL-primary-POOL', 'DIRECT']},
        'BAL-primary-POOL': {'all': [PRIMARY_CHANNEL]},
        RESERVE_ROUTE: {'all': ['REJECT', 'BAL-reserve-POOL']},
        'BAL-reserve-POOL': {'all': [RESERVE_CHANNEL]},
        PRIMARY_CHANNEL: {}, RESERVE_CHANNEL: {},
    }
    return db, selector, proxies


class SubscriptionTasksTests(unittest.TestCase):
    def test_reads_limit_expiry_and_explicit_unlimited_values(self):
        usage = {
            'primary': SOURCE['usage'],
            'reserve': RESERVE['usage'],
            'unlimited': {'total': 0, 'expire': 0},
            'expiry': {'expire': NOW},
        }
        queue = SimpleNamespace(mutation_lock=Lock())
        with (patch('subscription_tasks.refresh_usage', side_effect=lambda sid, **_: (True, usage[sid])) as query,
              patch('subscription_tasks.time.time', return_value=NOW)):
            primary = subscription_tasks.status('primary', queue=queue)
            query.assert_called_once_with('primary', commit_lock=queue.mutation_lock)
            self.assertEqual(primary, {'known': True, 'limit_reached': True, 'expired': False, 'ended': True,
                                       'usable': False, 'used_bytes': 100, 'limit_bytes': 100,
                                       'remaining_bytes': 0, 'remaining_mib': 0, 'remaining_seconds': 60,
                                       'expires_at': NOW + 60})
            reserve = subscription_tasks.status('reserve', queue=queue)
            self.assertEqual(reserve['remaining_bytes'], 40)
            self.assertEqual(reserve['remaining_mib'], 0)
            unlimited = subscription_tasks.status('unlimited', queue=queue)
            self.assertTrue(unlimited['usable'])
            self.assertNotIn('remaining_bytes', unlimited)
            self.assertNotIn('remaining_mib', unlimited)
            self.assertNotIn('remaining_seconds', unlimited)
            expired = subscription_tasks.status('expiry', queue=queue)
            self.assertTrue(expired['ended'] and expired['expired'])
            self.assertFalse(expired['known'] or expired['usable'])
            self.assertNotIn('remaining_mib', expired)
            self.assertEqual(expired['remaining_seconds'], 0)

    def test_status_uses_current_request_and_never_uses_old_quota_on_missing_data(self):
        queue = SimpleNamespace(mutation_lock=Lock())
        with patch('subscription_tasks.refresh_usage', side_effect=[
                (True, None), (True, {'total': 80, 'download': 25, 'expire': 0}), ValueError('Provider error')]):
            unknown = subscription_tasks.status('primary', queue=queue)
            self.assertTrue(all(value is False for value in unknown.values()))
            self.assertNotIn('remaining_mib', unknown)
            partial = subscription_tasks.status('primary', queue=queue)
            self.assertFalse(partial['known'] or partial['ended'] or partial['usable'])
            self.assertNotIn('remaining_bytes', partial)
            self.assertNotIn('remaining_mib', partial)
            with self.assertRaisesRegex(ValueError, 'Provider error'):
                subscription_tasks.status('primary', queue=queue)

    def test_legacy_switch_ignores_stale_usage_snapshot(self):
        stale = {**SOURCE, 'usage_updated': '2024-12-31 23:49 UTC'}
        self.assertFalse(subscription_tasks._subscription_status(stale, NOW)['ended'])

    def test_switch_uses_guarded_subscription_route_and_is_idempotent(self):
        db, selector, proxies = fixture()
        queue = SimpleNamespace(mutation_lock=Lock())
        controls = {'main_proxy': PRIMARY_ROUTE}

        def change(target):
            self.assertTrue(queue.mutation_lock.locked())
            controls['main_proxy'] = selector['now'] = target
            return {'success': True}

        with (patch('subscription_tasks.proxy_manager.read', return_value=db),
              patch('routing_panel.global_info', return_value=selector),
              patch('routing_panel.api_json', return_value={'proxies': proxies}),
              patch('routing_panel.read_settings', return_value=controls),
              patch('configuration_draft.status', return_value={'pending': False}),
              patch('subscription_tasks.time.time', return_value=NOW),
              patch('task_templates.change_main_route', side_effect=change) as update):
            self.assertTrue(subscription_tasks.switch('primary', 'reserve', RESERVE_ROUTE, queue=queue))
            self.assertTrue(subscription_tasks.switch('primary', 'reserve', RESERVE_ROUTE, queue=queue))
            update.assert_called_once_with(RESERVE_ROUTE)

    def test_switch_refuses_shared_source_draft_and_runtime_foreign_reserve(self):
        db, selector, proxies = fixture()
        queue = SimpleNamespace(mutation_lock=Lock())
        controls = {'main_proxy': 'LOADBALANCE'}
        selector['now'] = 'LOADBALANCE'

        with (patch('subscription_tasks.proxy_manager.read', return_value=db),
              patch('routing_panel.global_info', return_value=selector),
              patch('routing_panel.api_json', return_value={'proxies': proxies}),
              patch('routing_panel.read_settings', return_value=controls),
              patch('configuration_draft.status', return_value={'pending': True}),
              patch('subscription_tasks.time.time', return_value=NOW),
              patch('task_templates.change_main_route') as update):
            self.assertFalse(subscription_tasks.switch('primary', 'reserve', RESERVE_ROUTE, queue=queue))
            controls['main_proxy'] = selector['now'] = PRIMARY_CHANNEL
            with self.assertRaisesRegex(ValueError, 'черновика'):
                subscription_tasks.switch('primary', 'reserve', RESERVE_ROUTE, queue=queue)
            proxies['BAL-reserve-POOL']['all'].append(PRIMARY_CHANNEL)
            with self.assertRaisesRegex(ValueError, 'другой подписке'):
                subscription_tasks.switch('primary', 'reserve', RESERVE_ROUTE, queue=queue)
            update.assert_not_called()
