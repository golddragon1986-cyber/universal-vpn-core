"""Verify DIRECT bypass and TRANSIT routing for domains and networks."""
import ipaddress
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch


PANEL = Path(__file__).resolve().parents[1] / 'vendor' / 'panel' / 'panel'
sys.path.insert(0, str(PANEL))
import client_policy
import network_priority
import quick_report
import route_batch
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
    def test_capacity_counts_compiled_exports_manual_routes_and_direct_networks(self):
        manual_net = '9.21.0.0/24'
        exports = [str(ipaddress.IPv4Address(0x09140000 + i)) + '/32' for i in range(999)]
        compiled = (network_priority.EXPORT_START + ''.join(f'# {net}\n' for net in [*exports, manual_net])
                    + network_priority.EXPORT_END)
        desired = [{'net': manual_net, 'target': 'SELECTOR', 'enabled': True}]
        router = Router()
        with patch.object(router, 'addresses', return_value=[], create=True), \
                patch.object(router_routes, 'server_ips', return_value=[]), \
                patch.object(router_routes, 'read_targets', return_value={}):
            plan = quick_report.route_plan(router, [], [], desired, compiled=compiled)
            self.assertEqual(plan['planned'], 1000)
            self.assertFalse(plan['blocked'])
            quick_report.require_route_capacity(plan['planned'])
            compiled += network_priority.DIRECT_START + '# 9.22.0.0/24\n' + network_priority.DIRECT_END
            plan = quick_report.route_plan(router, [], [], desired, compiled=compiled)
            self.assertEqual(plan['planned'], 1001)
            self.assertTrue(plan['blocked'])
            with self.assertRaisesRegex(ValueError, '1001.*1000'):
                quick_report.require_route_capacity(plan['planned'])

    def test_rule_editor_can_stage_explicit_export_for_scenario_networks(self):
        from service_routes_panel import handle_action

        data = {'action': ['service_save'], 'owner_scenario': ['outside-ru'], 'name': ['Rule'],
                'target': ['TRANSIT'], 'domains': ['9.20.0.0/24;example.com'], 'export_routeros': ['1', '0']}
        with patch('service_routes_panel.read_services', return_value=[]), \
                patch('service_routes_panel.route_targets', return_value=['TRANSIT']), \
                patch('routing_panel.read_settings', return_value={'main_proxy': 'SELECTOR'}), \
                patch('service_routes_panel.apply_services') as save:
            handle_action(data)
            rule = save.call_args.args[0][0]
            self.assertTrue(service_network_policy.export_selected(rule, 'main'))
            self.assertFalse(service_network_policy.export_selected(
                {key: value for key, value in rule.items() if key != 'routeros_export'}, None,
            ))
            with self.assertRaisesRegex(ValueError, '999'):
                handle_action({**data, 'domains': ['example.com']})

    def test_apply_checks_compiled_limit_before_changing_routeros(self):
        routes = [str(ipaddress.IPv4Address(0x09140000 + i)) + '/32' for i in range(1001)]
        compiled = network_priority.EXPORT_START + ''.join(f'# {net}\n' for net in routes) + network_priority.EXPORT_END
        router = Mock()
        router.routes.return_value = []
        router.rules.return_value = []
        router.addresses.return_value = []
        data = {'route_token': [router_routes.TOKEN], 'baseline': [route_batch.fingerprint([])], 'draft': ['[]']}
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            candidate = root / 'default_config_candidate.yaml'
            candidate.write_text('rules:\n', encoding='utf-8')
            write = lambda path, raw: path.write_bytes(raw)
            with patch.object(router_routes, 'ROOT', root), \
                    patch.object(router_routes, 'TARGETS', root / 'targets.json'), \
                    patch.object(router_routes, 'JOURNAL', root / 'journal.json'), \
                    patch.object(router_routes, 'Router', return_value=router), \
                    patch.object(router_routes, 'target_choices', return_value=[]), \
                    patch.object(router_routes, 'server_ips', return_value=[]), \
                    patch.object(router_routes, 'saved_files', return_value={candidate: candidate.read_bytes()}), \
                    patch.object(router_routes, 'write', write), \
                    patch.object(route_batch, 'write', write), \
                    patch.object(client_policy, 'owned_snapshot', return_value={}), \
                    patch.object(router_routes, 'sync_container', side_effect=lambda *args, **kwargs: candidate.write_text(compiled, encoding='utf-8')), \
                    patch.object(router_routes, 'ensure_wan_route') as wan:
                with self.assertRaisesRegex(ValueError, '1001.*1000'):
                    route_batch.apply(data, force=True)
                self.assertEqual(candidate.read_text(encoding='utf-8'), 'rules:\n')
                self.assertFalse(router_routes.JOURNAL.exists())
                router.call.assert_not_called()
                wan.assert_not_called()

    def test_priority_compiles_direct_bypass_and_transit_provider(self):
        direct = {'name': 'Direct', 'networks': ['9.20.0.0/24'], 'target': 'DIRECT', 'routeros_export': True}
        transit = {'name': 'Transit', 'networks': ['9.20.0.0/25'], 'target': 'TRANSIT', 'routeros_export': True}
        internal = {'name': 'VPN', 'networks': ['9.20.1.0/24', '9.20.1.0/24', '9.20.0.0/25'],
                    'target': 'SELECTOR', 'routeros_export': False}
        rows = [direct, transit, internal]
        with tempfile.TemporaryDirectory() as folder, \
             patch.object(network_priority, 'ROOT', Path(folder)), \
             patch.object(network_priority, 'CANDIDATE', Path(folder) / 'candidate.yaml'), \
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
            network_priority.CANDIDATE.write_text(result, encoding='utf-8')
            self.assertEqual(network_priority.internal_route_count(), 1)
            self.assertEqual(network_priority.apply(result).count(network_priority.INTERNAL_COUNT), 1)

    def test_transit_accepts_network_domain_and_mixed_rules(self):
        item = {'target': 'TRANSIT', 'networks': ['9.20.0.0/24']}
        service_network_policy.require_rule_target(item, 'LOADBALANCE')
        service_network_policy.require_rule_target({**item, 'domains': ['example.net']}, 'LOADBALANCE')
        domain = {'target': 'TRANSIT', 'domains': ['example.net']}
        service_network_policy.require_rule_target(domain, 'LOADBALANCE')
        self.assertFalse(service_network_policy.needs_capture(domain))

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

    def test_port_ingress_preserves_direct_precedence_and_scopes_fasttrack(self):
        router = Router()
        state = {'lists': {}}
        direct = {'9.20.0.0/24'}
        matches = (('tcp', '443'), ('udp', '8000-8050'))
        with patch.object(router_routes, 'ensure_wan_route'), \
                patch.object(router_routes, 'direct_networks', return_value=direct), \
                patch('transit_mode.active', return_value=False), \
                patch('transit_mode.active_port_matches', return_value=matches):
            client_policy.apply(router, [], state, direct=direct)
            scoped = [row for row in router.rows['ip/firewall/mangle']
                      if row['action'] in {'mark-routing', 'mark-connection'}]
            self.assertEqual(scoped[0]['dst-address-list'], client_policy.DIRECT_LIST)
            self.assertEqual([(row['protocol'], row['dst-port']) for row in scoped[1:3]], list(matches))
            mark = scoped[1]['new-connection-mark']
            self.assertEqual(scoped[1]['connection-mark'], 'no-mark')
            self.assertEqual(scoped[1]['connection-state'], 'new')
            self.assertEqual(scoped[3]['connection-mark'], mark)
            self.assertEqual(scoped[3]['new-routing-mark'], client_policy.TABLE)
            self.assertFalse(router.rows['ip/firewall/nat'])
            fasttrack = [row for row in router.rows['ip/firewall/filter']
                         if 'connection-mark' in row]
            self.assertEqual([row['connection-mark'] for row in fasttrack], [mark])
            self.assertEqual(fasttrack[0]['connection-state'], 'established,related')
            self.assertIsNone(client_policy.sync_transit(router))
            snapshot = client_policy.owned_snapshot(router)
            client_policy.clear(router)
            client_policy.restore(router, snapshot)
            self.assertIsNone(client_policy.sync_transit(router))

    def test_sync_repairs_and_removes_scoped_ingress(self):
        router = Router()
        state = {'lists': {}}
        with patch.object(router_routes, 'ensure_wan_route'), \
                patch.object(router_routes, 'direct_networks', return_value=set()), \
                patch.object(client_policy, 'read', return_value=[]), \
                patch('client_panel.read_state', return_value=state), \
                patch('transit_mode.active', return_value=False), \
                patch('transit_mode.active_port_matches', return_value=(('tcp', '8443'),)) as ports:
            self.assertIsNotNone(client_policy.sync_transit(router))
            self.assertIsNone(client_policy.sync_transit(router))
            router.rows['ip/firewall/filter'].clear()
            self.assertIsNotNone(client_policy.sync_transit(router))
            self.assertTrue(router.rows['ip/firewall/filter'])
            ports.return_value = ()
            router.rows['ip/firewall/mangle'].clear()
            self.assertIsNotNone(client_policy.sync_transit(router))
            self.assertTrue(all(not entries for entries in router.rows.values()))

    def test_scoped_ingress_runtime_only_matches_forwarded_interface(self):
        with tempfile.TemporaryDirectory() as folder:
            base = Path(folder)
            for name in ('veth', 'mihomo'):
                (base / name).mkdir()
            (base / 'veth/type').write_text('1')
            (base / 'mihomo/tun_flags').touch()
            output = Mock(returncode=0, stdout='', stderr='')
            with patch.object(client_policy, 'Path', return_value=base), \
                    patch.object(client_policy, 'read', return_value=[]), \
                    patch.object(client_policy.subprocess, 'run', return_value=output) as commands, \
                    patch('transit_mode.active', return_value=False), \
                    patch('transit_mode.active_port_matches', return_value=(('udp', '443'),)):
                client_policy.runtime()
            actual = [call.args[0] for call in commands.call_args_list]
            self.assertIn(['ip', '-4', 'route', 'replace', 'table', '206', 'default', 'dev', 'mihomo'], actual)
            self.assertIn(['ip', '-4', 'rule', 'add', 'pref', '8099', 'iif', 'veth', 'lookup', '206'], actual)
