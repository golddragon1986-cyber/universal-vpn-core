"""Focused checks for the TRANSIT template and bounded DNS answer cache."""
import importlib.util
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import types
import unittest
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / 'vendor' / 'panel'


def load(name, filename):
    spec = importlib.util.spec_from_file_location(name, PANEL / 'panel' / filename)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def read_name(packet, offset):
    while packet[offset]:
        if packet[offset] & 0xc0 == 0xc0:
            return '', offset + 2
        offset += packet[offset] + 1
    return '', offset + 1


with patch.dict(sys.modules, dns_panel=types.SimpleNamespace(read_name=read_name)):
    cache = load('dns_response_cache', 'dns_response_cache.py')
transit = load('transit_mode', 'transit_mode.py')
scenarios = load('quick_scenarios', 'quick_scenarios.py')
network_policy = load('service_network_policy', 'service_network_policy.py')


def packet(ident, ttl=30, flags=0x8180):
    question = b'\x01a\x04test\x00\x00\x01\x00\x01'
    answer = b'\xc0\x0c' + struct.pack('!HHIH', 1, 1, ttl, 4) + b'\x01\x02\x03\x04'
    return struct.pack('!6H', ident, flags, 1, 1, 0, 0) + question + answer


def query(ident):
    return struct.pack('!6H', ident, 0x100, 1, 0, 0, 0) + b'\x01a\x04test\x00\x00\x01\x00\x01'


class CacheTests(unittest.TestCase):
    def setUp(self):
        cache.clear()

    def test_transaction_and_ttl(self):
        original = packet(1)
        query = packet(2)
        with patch.object(cache.time, 'monotonic', return_value=100):
            cache.put(('TRANSIT', b'a'), original)
        with patch.object(cache.time, 'monotonic', return_value=102.2):
            reply = cache.get(('TRANSIT', b'a'), query)
        self.assertEqual(struct.unpack_from('!H', reply)[0], 2)
        self.assertEqual(struct.unpack_from('!I', reply, len(reply) - 10)[0], 28)
        self.assertIsNone(cache.get(('DIRECT', b'a'), query))

    def test_expiry_and_invalid_response(self):
        query = packet(2)
        with patch.object(cache.time, 'monotonic', return_value=100):
            cache.put('short', packet(1, ttl=1))
            cache.put('negative', packet(1, flags=0x8183))
        with patch.object(cache.time, 'monotonic', return_value=102):
            self.assertIsNone(cache.get('short', query))
        self.assertIsNone(cache.get('negative', query))

    def test_forwarder_reuses_answer_only_for_same_route(self):
        calls = []
        dns = types.SimpleNamespace(
            read_name=read_name,
            read_settings=lambda: {'servers': [{'enabled': True, 'name': 'test',
                                                 'address': '1.1.1.1', 'route': 'DIRECT'}]},
            bootstrap_servers=lambda _values: [],
            exchange=lambda _server, _name, _qtype, **kwargs: (
                calls.append(kwargs.get('routed')) or packet(struct.unpack_from('!H', kwargs['request'])[0])),
            receive=lambda *_args: b'')
        zones = types.SimpleNamespace(match=lambda _name: None)
        with patch.dict(sys.modules, dns_panel=dns, dns_response_cache=cache,
                        local_dns_zones=zones):
            forwarder = load('dns_forwarder', 'dns_forwarder.py')
            self.assertEqual(forwarder.resolve(query(1), 'TRANSIT')[:2], b'\x00\x01')
            self.assertEqual(forwarder.resolve(query(2), 'TRANSIT')[:2], b'\x00\x02')
            self.assertEqual(forwarder.resolve(query(3), 'DIRECT')[:2], b'\x00\x03')
        self.assertEqual(calls, ['TRANSIT', 'DIRECT'])


class TransitTests(unittest.TestCase):
    def test_outside_ru_uses_saved_rules_before_the_fallback(self):
        settings = {'quick_scenario': 'outside-ru', 'outside_ru_geodata': True}
        domains = {'name': 'ru-available-only-inside', 'quick_scenario': 'outside-ru',
                   'target': 'TRANSIT', 'domains': ['example.org']}
        networks = {'name': 'geoip-ru', 'quick_scenario': 'outside-ru', 'target': 'TRANSIT'}
        with patch.dict(sys.modules, routing_panel=types.SimpleNamespace(read_settings=lambda: settings)):
            manual = {'name': 'Other'}
            self.assertEqual(scenarios.service_rows([manual, domains, networks]), [manual, domains, networks])
        self.assertEqual(network_policy.dns_answer(domains, 'TRANSIT'), 'fake-ip')
        self.assertEqual(network_policy.dns_answer({'target': 'DIRECT'}, 'DIRECT'), 'real-ip')

        source = (PANEL / 'default-config.yaml').read_text(encoding='utf-8')
        source = source.replace('rule-providers:\n', 'rule-providers:\n  # BEGIN NETWORK-PRIORITY-PROVIDERS\n'
                                '  # END NETWORK-PRIORITY-PROVIDERS\n')
        source = source.replace('  # END SERVICE-ROUTES', '  - DOMAIN,example.org,TRANSIT\n  # END SERVICE-ROUTES')
        source = source.replace('  - RULE-SET,RU-BLOCKED,SELECTOR',
                                '  # BEGIN NETWORK-PRIORITY\n  - IP-CIDR,203.0.113.0/24,TRANSIT,no-resolve\n'
                                '  # END NETWORK-PRIORITY\n  - RULE-SET,RU-BLOCKED,SELECTOR')
        composed = scenarios.compose(source, settings)
        self.assertLess(composed.index('DOMAIN,example.org,TRANSIT'), composed.index('IP-CIDR,203.0.113.0/24,TRANSIT'))
        self.assertLess(composed.index('IP-CIDR,203.0.113.0/24,TRANSIT'), composed.index('MATCH,SELECTOR'))
        self.assertNotIn('    - MATCH,fake-ip\n', composed)
        self.assertEqual(scenarios.compose(composed, settings), composed)
        legacy = scenarios.compose(source, {'quick_scenario': 'outside-ru'})
        self.assertIn('  - DOMAIN-SUFFIX,ru,TRANSIT\n', legacy)
        self.assertNotIn('    - MATCH,fake-ip\n', legacy)

    def test_domain_transit_uses_fake_ip_with_real_ip_default(self):
        manual = {'dns_answer': 'real-ip', 'domains': ['example.org']}
        self.assertEqual(network_policy.dns_answer(manual, 'TRANSIT', real_ip_default=True), 'fake-ip')
        self.assertEqual(network_policy.dns_answer({}, 'LOADBALANCE', real_ip_default=True), 'real-ip')

    def test_unmatched_capture_uses_main_route_and_restores_direct(self):
        source = (PANEL / 'default-config.yaml').read_text(encoding='utf-8')
        with patch.object(transit, 'capture_mode', return_value="main"):
            captured = transit.with_fallback(source)
            self.assertIn('  - MATCH,SELECTOR # TRANSIT-FALLBACK\n', captured)
            self.assertEqual(transit.with_fallback(captured), captured)
        with patch.object(transit, 'capture_mode', return_value=None):
            self.assertEqual(transit.with_fallback(captured), source)

    def test_standalone_transit_captures_only_when_not_exported(self):
        routing = types.SimpleNamespace(read_settings=lambda: {
            'main_proxy': 'DIRECT', 'services_enabled': True})
        rule = {'enabled': True, 'target': 'TRANSIT', 'networks': ['203.0.113.1/32'], 'routeros_export': False}
        services = types.SimpleNamespace(read_services=lambda: [rule])
        with patch.dict(sys.modules, routing_panel=routing, service_routes_panel=services,
                        quick_scenarios=scenarios, service_network_policy=network_policy):
            self.assertEqual(transit.capture_mode(), 'rules')
            rule['routeros_export'] = True
            self.assertIsNone(transit.capture_mode())
            routing.read_settings = lambda: {'main_proxy': 'TRANSIT', 'services_enabled': False}
            self.assertTrue(transit.active())
            routing.read_settings = lambda: {'main_proxy': 'DIRECT', 'services_enabled': False}
            self.assertFalse(transit.active())

    def test_large_vpn_rule_captures_traffic_without_changing_the_fallback(self):
        from ipaddress import IPv4Address
        routing = types.SimpleNamespace(read_settings=lambda: {
            'main_proxy': 'LOADBALANCE', 'services_enabled': True, 'quick_scenario': 'custom'})
        networks = [f'{IPv4Address(0xcb000000 + index)}/32' for index in range(1001)]
        rule = {'target': 'SELECTOR', 'networks': networks[:999] + [networks[0], '2001:db8::/32']}
        services = types.SimpleNamespace(read_services=lambda: [rule])
        with patch.dict(sys.modules, routing_panel=routing, service_routes_panel=services,
                        quick_scenarios=scenarios, service_network_policy=network_policy):
            self.assertFalse(transit.active())
            rule['networks'].append(networks[999])
            self.assertEqual(transit.capture_mode(), "rules")
            network_policy.require_vpn_target(rule, 'DIRECT')
            rule['networks'].append(networks[-1])
            self.assertTrue(transit.active())
            source = (PANEL / 'default-config.yaml').read_text(encoding='utf-8')
            self.assertEqual(transit.with_fallback(source), source)
            network_policy.require_vpn_target(rule, 'LOADBALANCE')
            with self.assertRaises(ValueError):
                network_policy.require_vpn_target(rule, 'DIRECT')
            rule['target'] = 'TRANSIT'
            with self.assertRaises(ValueError):
                network_policy.require_vpn_target(rule, 'LOADBALANCE')
            rule['quick_scenario'] = 'outside-ru'
            self.assertFalse(transit.active())

    def test_scoped_port_matches_do_not_enable_broad_capture(self):
        settings = {'main_proxy': 'DIRECT', 'services_enabled': True, 'quick_scenario': 'blocked'}
        routing = types.SimpleNamespace(read_settings=lambda: settings)
        tcp = {'protocol': 'tcp', 'ports': '443'}
        udp = {'protocol': 'udp', 'ports': '443,8000-8050'}
        items = [
            {'name': 'scoped', 'target': 'DIRECT', 'quick_scenario': 'blocked', 'port_matches': [tcp, udp]},
            {'target': 'REJECT', 'port_matches': [tcp]},
            {'target': 'PASS', 'port_matches': [{'protocol': 'tcp', 'ports': '8443'}]},
            {'target': 'SELECTOR', 'enabled': False, 'port_matches': [{'protocol': 'tcp', 'ports': '25'}]},
            {'name': 'inactive', 'target': 'DIRECT', 'quick_scenario': 'all', 'port_matches': [{'protocol': 'udp', 'ports': '123'}]},
        ]
        services = types.SimpleNamespace(read_services=lambda: items)
        with patch.dict(sys.modules, routing_panel=routing, service_routes_panel=services,
                        quick_scenarios=scenarios, service_network_policy=network_policy):
            self.assertIsNone(transit.capture_mode())
            self.assertEqual(transit.active_port_matches(), (('tcp', '443'), ('udp', '443,8000-8050')))
            settings['services_enabled'] = False
            self.assertEqual(transit.active_port_matches(), ())

    def test_explicit_export_is_independent_of_capture(self):
        rule = {'target': 'SELECTOR', 'networks': ['203.0.113.1/32']}
        self.assertTrue(network_policy.export_selected(rule, None))
        self.assertFalse(network_policy.export_selected(rule, 'main'))
        rule['routeros_export'] = True
        self.assertTrue(network_policy.export_selected(rule, 'main'))
        self.assertFalse(network_policy.needs_capture(rule))
        self.assertTrue(network_policy.can_export(rule, 999))
        self.assertFalse(network_policy.can_export(rule, 1000))
        rule['routeros_export'] = False
        self.assertFalse(network_policy.export_selected(rule, None))
        self.assertTrue(network_policy.needs_capture(rule))
        rule['target'] = 'PASS'
        self.assertFalse(network_policy.needs_capture(rule))

    def test_template_upgrade_is_idempotent(self):
        source = (PANEL / 'default-config.yaml').read_text(encoding='utf-8')
        legacy = source.replace('      - TRANSIT\n', '', 1).replace(
            '  - name: TRANSIT\n    type: select\n    proxies:\n      - DIRECT\n', '', 1)
        upgraded = transit.with_group(legacy)
        self.assertEqual(upgraded.count('  - name: TRANSIT\n'), 1)
        self.assertEqual(transit.with_group(upgraded), upgraded)

    def test_sniffer_only_when_transit_active(self):
        source = (PANEL / 'default-config.yaml').read_text(encoding='utf-8')
        with patch.object(transit, 'sniffer_active', return_value=True), \
                patch.object(transit, '_domain_port_matches', return_value={'tcp': [], 'udp': []}):
            enabled = transit.with_sniffer(source)
            self.assertIn('force-dns-mapping: true', enabled)
            self.assertEqual(transit.with_sniffer(enabled), enabled)
        with patch.object(transit, 'sniffer_active', return_value=False):
            self.assertEqual(transit.with_sniffer(enabled), source)

    def test_client_transit_enables_sniffer_without_global_capture(self):
        clients = types.SimpleNamespace(read=lambda: [
            {'enabled': True, 'route': 'TRANSIT'}])
        with patch.object(transit, 'active', return_value=False), \
             patch.dict(sys.modules, client_policy=clients):
            self.assertTrue(transit.sniffer_active())

    def test_domain_port_rules_extend_only_matching_managed_sniffers(self):
        source = (PANEL / 'default-config.yaml').read_text(encoding='utf-8')
        clients = types.SimpleNamespace(read=lambda: [])
        rules = [
            {'domains': ['example.net'], 'port_matches': [
                {'protocol': 'tcp', 'ports': '443,10443'},
                {'protocol': 'udp', 'ports': '8443,15443-15445'},
            ]},
            {'networks': ['203.0.113.1/32'], 'port_matches': [
                {'protocol': 'tcp', 'ports': '2222'},
            ]},
        ]
        with patch.object(transit, 'active', return_value=False), \
                patch.object(transit, '_active_port_rules', return_value=rules), \
                patch.dict(sys.modules, client_policy=clients, service_network_policy=network_policy):
            enabled = transit.with_sniffer(source)
            self.assertIn('HTTP:\n      ports: [80, 8080-8880, 10443, 443]', enabled)
            self.assertIn('TLS:\n      ports: [443, 8443, 10443]', enabled)
            self.assertIn('QUIC:\n      ports: [443, 8443, 15443-15445]', enabled)
            self.assertNotIn('2222', enabled)
            self.assertEqual(transit.with_sniffer(enabled), enabled)
            custom = source + 'sniffer:\n  enable: false\n'
            self.assertEqual(transit.with_sniffer(custom), custom)

    def test_mihomo_accepts_transit_config(self):
        candidate = Path('/etc/mihomo/default_config_candidate.yaml')
        if not candidate.exists(): self.skipTest('No live Mihomo candidate')
        with patch.object(transit, 'sniffer_active', return_value=True):
            config = transit.with_sniffer(transit.with_group(candidate.read_text()))
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'transit.yaml'
            path.write_text(config)
            result = subprocess.run(['mihomo', '-t', '-d', '/etc/mihomo', '-f', str(path)],
                                    capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 0, (result.stdout + result.stderr)[-1600:])


if __name__ == '__main__':
    unittest.main()
