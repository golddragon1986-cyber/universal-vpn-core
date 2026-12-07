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
        subscriptions = {
            'primary': SOURCE,
            'reserve': RESERVE,
            'unlimited': {'updated': FRESH, 'usage': {'total': 0, 'expire': 0}},
            'expiry': {'usage_updated': FRESH, 'usage': {'expire': NOW}},
        }
        with (patch('subscription_tasks.proxy_manager.read', return_value={'subscriptions': subscriptions}),
              patch('subscription_tasks.time.time', return_value=NOW)):
            primary = subscription_tasks.status('primary')
            self.assertEqual(primary, {'known': True, 'limit_reached': True, 'expired': False, 'ended': True,
                                       'usable': False, 'used_bytes': 100, 'limit_bytes': 100,
                                       'remaining_bytes': 0, 'expires_at': NOW + 60})
            self.assertEqual(subscription_tasks.status('reserve')['remaining_bytes'], 40)
            unlimited = subscription_tasks.status('unlimited')
            self.assertTrue(unlimited['usable'])
            self.assertNotIn('remaining_bytes', unlimited)
            expired = subscription_tasks.status('expiry')
            self.assertTrue(expired['ended'] and expired['expired'])
            self.assertFalse(expired['known'] or expired['usable'])

    def test_stale_and_partial_status_cannot_establish_usable_reserve(self):
        subscriptions = {
            'stale': {**SOURCE, 'usage_updated': '2024-12-31 23:49 UTC'},
            'partial': {'usage_updated': FRESH, 'usage': {'total': 80, 'download': 25, 'expire': 0}},
        }
        with (patch('subscription_tasks.proxy_manager.read', return_value={'subscriptions': subscriptions}),
              patch('subscription_tasks.time.time', return_value=NOW)):
            stale = subscription_tasks.status('stale')
            self.assertTrue(all(value is False for value in stale.values()))
            self.assertEqual(subscription_tasks.status('absent'), stale)
            partial = subscription_tasks.status('partial')
            self.assertFalse(partial['known'] or partial['ended'] or partial['usable'])
            self.assertNotIn('remaining_bytes', partial)

    def test_choices_exclude_mixed_balancers_and_unavailable_servers(self):
        db, selector, _ = fixture()
        db['balancers']['BAL-mixed'] = {'name': 'Mixed', 'members': ['sub:reserve'], 'failure': PRIMARY_ROUTE}
        db['balancers']['BAL-shared'] = {'name': 'Shared', 'members': ['sub:reserve'], 'failure': 'LOADBALANCE'}
        selector['all'].extend(['BAL-mixed', 'BAL-shared'])
        self.assertEqual(subscription_tasks.eligible_routes(db, selector), {
            'primary': [(PRIMARY_ROUTE, '⇄ Primary balancer')],
            'reserve': [(RESERVE_ROUTE, '⇄ Reserve balancer')],
        })
        db['balance_overrides'] = {'Reserve node': False}
        self.assertNotIn('reserve', subscription_tasks.eligible_routes(db, selector))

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
