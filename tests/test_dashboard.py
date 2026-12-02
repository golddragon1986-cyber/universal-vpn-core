from collections import deque
from pathlib import Path
import sys
import unittest
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / 'vendor' / 'panel' / 'panel'
sys.path.insert(0, str(PANEL))
import dashboard
import manage_ru_blocked


class DashboardTests(unittest.TestCase):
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
