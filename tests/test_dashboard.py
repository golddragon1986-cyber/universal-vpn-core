from collections import deque
from contextlib import nullcontext
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch


PANEL = Path(__file__).resolve().parents[1] / 'vendor' / 'panel' / 'panel'
sys.path.insert(0, str(PANEL))
import dashboard
import manage_ru_blocked
from quick_failover import ScenarioPair


class DashboardTests(unittest.TestCase):
    def test_container_memory_reads_cgroup_usage_and_limit(self):
        with TemporaryDirectory() as directory:
            cgroup = Path(directory)
            (cgroup / 'memory.current').write_text('77594624\n', encoding='ascii')
            limit = cgroup / 'memory.max'
            limit.write_text('209715200\n', encoding='ascii')
            with patch.object(dashboard, 'CGROUP_MEMORY', cgroup):
                self.assertEqual(dashboard.container_memory(), (77594624, 209715200))
                limit.write_text('max\n', encoding='ascii')
                self.assertEqual(dashboard.container_memory(), (77594624, None))
                (cgroup / 'memory.current').unlink()
                self.assertEqual(dashboard.container_memory(), (None, None))

    def test_resource_samples_keep_container_memory_when_routeros_is_unavailable(self):
        router = Mock()
        router.call.side_effect = [
            {'cpu-load': '4', 'free-memory': '300', 'total-memory': '1024'},
            RuntimeError('RouterOS unavailable'),
        ]
        with patch.multiple(dashboard, RESOURCES=deque(), SYSTEM_INFO={}), \
                patch.object(dashboard, 'local_system_info', return_value={}), \
                patch.object(dashboard, 'container_memory', side_effect=[(70, 200), (75, 200)]), \
                patch.object(dashboard.time, 'time', side_effect=[1000, 1015]), \
                patch.object(dashboard.time, 'monotonic', side_effect=[100, 115]), \
                patch.object(dashboard.time, 'sleep', side_effect=[None, StopIteration]), \
                patch.object(dashboard.CHANGES, 'publish'), \
                patch('router_routes.Router', return_value=router), \
                patch('vpn_components.used_bytes', return_value=0):
            with self.assertRaises(StopIteration):
                dashboard.collect_resources()
            self.assertEqual(list(dashboard.RESOURCES),
                             [[1000, 4, 724, 1024, 70, 200], [1015, None, None, None, 75, 200]])

    def test_dashboard_can_compare_all_traffic_with_a_vpn(self):
        handler = object.__new__(manage_ru_blocked.Handler)
        handler.path = '/api/dashboard?minutes=60&channel=&channel=example'
        handler.headers = {}
        payloads = []
        handler.send_json = payloads.append

        with patch.object(dashboard, 'snapshot', return_value={}) as snapshot:
            handler.do_GET()

        snapshot.assert_called_once_with(60, ['', 'example'])
        self.assertEqual(payloads, [{}])

    def test_dashboard_routing_keeps_active_and_draft_separate_and_resolves_owned_pair(self):
        selected = {'main_proxy': 'CHANNEL-main', 'quick_scenario': 'scenario-1',
                    'scenario_profiles': {'scenario-1': {}, 'scenario-2': {}}}
        active = {'main_proxy': 'CHANNEL-backup', 'quick_scenario': 'scenario-2'}
        pair = ScenarioPair('scenario-1', 'scenario-2', True, 'group-id', 'Group', True)
        with patch('configuration_draft.preview', return_value=nullcontext()), \
                patch('configuration_draft.applied', return_value=nullcontext()), \
                patch('routing_panel.read_settings', side_effect=[selected, active]), \
                patch('proxy_manager.read', return_value={'nodes': []}), \
                patch('quick_failover.configured_scenario_pairs', return_value=(pair,)):
            self.assertEqual(dashboard.routing_status(), {
                'route': {'active': 'CHANNEL-backup', 'selected': 'CHANNEL-main'},
                'scenario': {'active': 'failover:group-id', 'selected': 'failover:group-id'},
            })

    def test_dashboard_reports_explicit_subscription_selection_independently_of_route(self):
        profiles = {'scenario-1': {}, 'scenario-2': {}}
        pair = ScenarioPair('scenario-1', 'scenario-2', True, 'group-id', 'Group', True)
        db = {'nodes': [
            {'proxy': {'name': name}, 'provider_profile': {'rules': []}}
            for name in ('Plan VPN', 'Second & profile')
        ]}
        saved = {'quick_scenario': 'scenario-1', 'scenario_profiles': profiles}
        normal = 'failover:group-id'
        first = 'subscription:Plan VPN'
        second = 'subscription:Second & profile'
        for active_route, draft_route, active_id, draft_id in (
            ('LOADBALANCE', 'CHANNEL-Plan-VPN', normal, normal),
            ('LOADBALANCE', 'CHANNEL-Plan-VPN', normal, first),
            ('CHANNEL-Plan-VPN', 'CHANNEL-Plan-VPN', first, normal),
            ('CHANNEL-Plan-VPN', 'CHANNEL-Second-profile', first, second),
            ('CHANNEL-Second-profile', 'LOADBALANCE', second, normal),
        ):
            active = {**saved, 'main_proxy': active_route}
            draft = {**saved, 'main_proxy': draft_route}
            if active_id != normal:
                active['subscription_scenario'] = active_id
            if draft_id != normal:
                draft['subscription_scenario'] = draft_id
            with self.subTest(active=active_route, draft=draft_route), \
                    patch('configuration_draft.preview', return_value=nullcontext()), \
                    patch('configuration_draft.applied', return_value=nullcontext()), \
                    patch('routing_panel.read_settings', side_effect=[draft, active]), \
                    patch('proxy_manager.read', return_value=db), \
                    patch('quick_failover.configured_scenario_pairs', return_value=(pair,)):
                scenario = {'active': active_id, 'selected': draft_id}
                if draft_id != normal:
                    scenario['normal'] = normal
                self.assertEqual(dashboard.routing_status(), {
                    'route': {'active': active_route, 'selected': draft_route}, 'scenario': scenario,
                })
                self.assertEqual(draft['quick_scenario'], 'scenario-1')
                self.assertEqual(active['quick_scenario'], 'scenario-1')

    def test_dashboard_uses_counter_deltas_and_ignores_a_core_reset(self):
        connections = [{'metadata': {'network': 'tcp'}}, {'metadata': {'network': 'udp'}}]
        initial = {'downloadTotal': 1_000_000, 'uploadTotal': 1_000_000, 'connections': connections}
        second = {**initial, 'downloadTotal': 31_000_000, 'uploadTotal': 16_000_000}
        with patch.multiple(dashboard, TRAFFIC=deque(), RESOURCES=deque(), PREVIOUS=None,
                            CONNECTIONS=None, CHANNELS=()), \
             patch.object(dashboard.time, 'time', side_effect=[1000, 1030, 1060, 1060]), \
             patch.object(dashboard.time, 'monotonic', side_effect=[100, 130, 160]):
            dashboard.observe_connections(initial, {'example': {'download': 0, 'upload': 0}})
            dashboard.observe_connections(second, {'example': {'download': 15_000_000, 'upload': 3_750_000}})
            dashboard.observe_connections(initial, {})
            snapshot = dashboard.snapshot(15, ['', 'example'])

        self.assertEqual(snapshot['traffic'], [(1030, [(8, 4), (4, 1)])])
        self.assertEqual(snapshot['connections'], [2, 1, 1])
