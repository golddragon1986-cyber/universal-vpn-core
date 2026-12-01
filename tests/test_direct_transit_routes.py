"""Verify that DIRECT destinations bypass Mihomo and TRANSIT remains an IP rule."""
import ipaddress
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / 'vendor' / 'panel' / 'panel'
sys.path.insert(0, str(PANEL))
import client_policy
import network_priority
import router_routes
import service_network_policy


class Router:
    cfg = {'bypass_table': 'wan'}

    def __init__(self):
        self.rows = {path: [] for path in client_policy.POLICY_PATHS}
        self.next_id = 1

    def routes(self):
        return [{'routing-table': 'wan', 'dst-address': '0.0.0.0/0', 'active': True}]

    def call(self, path, method='GET', payload=None):
        if method == 'GET':
            return self.rows[path]
        if method == 'PUT':
            row = {**payload, '.id': f'*{self.next_id:X}'}
            self.next_id += 1
            if 'place-before' in payload:
                index = next(i for i, current in enumerate(self.rows[path]) if current['.id'] == payload['place-before'])
                self.rows[path].insert(index, row)
            else:
                self.rows[path].append(row)
            return row
        path, identifier = path.rsplit('/', 1)
        self.rows[path] = [row for row in self.rows[path] if row['.id'] != identifier]


class DirectTransitTests(unittest.TestCase):
    def test_priority_compiles_direct_bypass_and_transit_provider(self):
        direct = {'name': 'Direct', 'networks': ['9.20.0.0/24'], 'target': 'DIRECT', 'routeros_export': True}
        transit = {'name': 'Transit', 'networks': ['9.20.0.0/25'], 'target': 'TRANSIT', 'routeros_export': True}
        rows = [direct, transit]
        with tempfile.TemporaryDirectory() as folder, \
             patch.object(network_priority, 'ROOT', Path(folder)), \
             patch.object(network_priority, 'write', lambda path, data: path.write_bytes(data)), \
             patch('routing_panel.read_settings', return_value={'services_enabled': True, 'main_proxy': 'LOADBALANCE'}), \
             patch('service_routes_panel.read_services', return_value=rows), \
             patch('vpn_balancers.labels', return_value={}), \
             patch.object(router_routes, 'read_targets', return_value={}):
            result = network_priority.apply('rule-providers:\nrules:\n  - MATCH,DIRECT\n')
            self.assertEqual(router_routes.service_networks(result), {'9.20.0.0/25'})
            self.assertEqual(router_routes.direct_networks(result), {'9.20.0.128/25'})
            self.assertIn(',TRANSIT,no-resolve', result)
            self.assertNotIn(',DIRECT,no-resolve', result)

    def test_transit_rejects_mixed_and_domain_only_rules(self):
        item = {'target': 'TRANSIT', 'networks': ['9.20.0.0/24']}
        service_network_policy.require_rule_target(item, 'LOADBALANCE')
        with self.assertRaisesRegex(ValueError, 'Транзит'):
            service_network_policy.require_rule_target({**item, 'domains': ['example.net']}, 'LOADBALANCE')
        with self.assertRaisesRegex(ValueError, 'Транзит'):
            service_network_policy.require_rule_target({'target': 'TRANSIT', 'domains': ['example.net']}, 'LOADBALANCE')

    def test_direct_is_bounded_even_when_ingress_export_is_disabled(self):
        networks = [str(ipaddress.IPv4Address(0x09140000 + i)) + '/32' for i in range(1000)]
        rule = {'target': 'DIRECT', 'networks': networks, 'routeros_export': False}
        service_network_policy.require_rule_target({**rule, 'networks': networks[:-1]}, 'LOADBALANCE')
        self.assertFalse(service_network_policy.needs_capture(rule))
        with self.assertRaisesRegex(ValueError, '999'):
            service_network_policy.require_rule_target(rule, 'LOADBALANCE')

    def test_direct_mark_survives_rollback_and_precedes_capture(self):
        router = Router()
        state = {'lists': {}}
        with patch.object(router_routes, 'ensure_wan_route'), patch('transit_mode.active', return_value=True):
            client_policy.apply(router, [], state, direct={'9.20.0.0/24'})
            clients = [row for row in router.rows['ip/firewall/mangle']
                       if row.get('chain') == client_policy.CHAIN and row['action'] == 'mark-routing']
            self.assertEqual([row['new-routing-mark'] for row in clients], ['wan', client_policy.TABLE])
            self.assertEqual(clients[0]['dst-address-list'], client_policy.DIRECT_LIST)
            snapshot = client_policy.owned_snapshot(router)
            client_policy.apply(router, [], state, direct=set())
            self.assertEqual(router.rows[client_policy.ADDRESS_LIST], [])
            client_policy.restore(router, snapshot)
            self.assertEqual(router.rows[client_policy.ADDRESS_LIST][0]['address'], '9.20.0.0/24')
            with patch.object(router_routes, 'direct_networks', return_value={'9.20.0.0/24'}):
                self.assertIsNone(client_policy.sync_transit(router))
