import builtins
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import runpy
import sys
import tempfile
import unittest
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / 'vendor' / 'panel'
sys.path.insert(0, str(PANEL / 'panel'))

import dns_panel
import network_priority
import quick_speed
import router_routes


class PortRouteTests(unittest.TestCase):
    settings = {'quick_scenario': 'whitelist', 'main_proxy': 'LOADBALANCE', 'services_enabled': True}
    services = [
        {'name': 'Only selected ports go direct', 'target': 'DIRECT', 'domains': ['mixed.example.org'],
         'regex_domains': [r'^(download|cdn)\.example\.org$'], 'networks': ['9.20.0.0/24'], 'geo_sets': ['EXTRA'],
         'routeros_export': True, 'port_matches': [{'protocol': 'tcp', 'ports': '80,443,8000-8050'}]},
        {'name': 'Port only', 'target': 'REJECT', 'port_matches': [{'protocol': 'udp', 'ports': '443'}]},
        {'name': 'Published to DNS', 'target': 'LOADBALANCE', 'domains': ['ordinary.example.org']},
        {'name': 'Current scenario', 'target': 'TRANSIT', 'quick_scenario': 'whitelist',
         'port_matches': [{'protocol': 'tcp', 'ports': '8443'}]},
        {'name': 'Inactive scenario', 'target': 'TRANSIT', 'quick_scenario': 'blocked',
         'port_matches': [{'protocol': 'tcp', 'ports': '5678'}]},
    ]
    transport = 'AND,((NETWORK,tcp),(DST-PORT,80/443/8000-8050))'
    inline_rule = f'AND,(({transport}),(RULE-SET,SERVICE-ORDER-0)),DIRECT'
    geo_rule = f'AND,(({transport}),(RULE-SET,EXTRA,no-resolve)),DIRECT'
    port_only_rule = 'AND,((NETWORK,udp),(DST-PORT,443)),REJECT'
    scenario_rule = 'AND,((NETWORK,tcp),(DST-PORT,8443)),TRANSIT'

    def test_build_keeps_port_conditions_and_does_not_export_or_change_dns_for_them(self):
        real_open, real_mkstemp = builtins.open, tempfile.mkstemp
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            template = folder / 'template.yaml'
            template.write_bytes((PANEL / 'default-config.yaml').read_bytes())
            servers = folder / 'srv.yaml'
            servers.write_text('proxies:\n', encoding='utf-8')
            extra = folder / 'extra.list'
            extra.write_text('9.20.1.0/24\n', encoding='utf-8')
            paths = {'/etc/mihomo/rules/panel-managed-template.yaml': template, '/etc/mihomo/srv.yaml': servers}

            def open_fixture(path, *args, **kwargs):
                return real_open(paths.get(str(path), path), *args, **kwargs)

            def temporary_file(*, prefix, dir):
                return real_mkstemp(prefix=prefix, dir=folder)

            with (patch.dict(sys.modules, dns_panel=dns_panel),
                  patch('builtins.open', open_fixture), patch('tempfile.mkstemp', temporary_file),
                  patch('durable_io.replace', side_effect=lambda source, _: Path(source).replace(template)),
                  patch('proxy_manager.read', return_value={'nodes': []}),
                  patch('retired_routes.disable_missing'), patch('vpn_balancers.labels', return_value={}),
                  patch('service_routes_panel.read_services', return_value=self.services),
                  patch('routing_panel.read_settings', return_value=self.settings),
                  patch('router_routes.read_targets', return_value={}), patch('transit_mode.capture_mode', return_value='main'),
                  patch('geodata_service_files.provider_file', return_value=(extra, 'ipcidr', 'text')),
                  patch.object(dns_panel, 'real_ip_default', return_value=False),
                  patch.object(dns_panel, 'apply_settings', side_effect=lambda text: text),
                  patch.object(network_priority, 'ROOT', folder / 'network-policy'),
                  patch.object(network_priority, 'write', side_effect=lambda path, value: path.write_bytes(value)),
                  redirect_stdout(StringIO())):
                runpy.run_path(str(PANEL / 'panel' / 'build-service-routes.py'))
            config = template.read_text(encoding='utf-8')

        for rule in (self.inline_rule, self.geo_rule, self.port_only_rule, self.scenario_rule):
            self.assertIn(rule, config)
        self.assertNotIn('DST-PORT,5678', config)
        self.assertLess(config.index(self.port_only_rule), config.index(self.scenario_rule))
        self.assertNotIn('IP-CIDR,9.20.0.0/24,DIRECT', config)
        self.assertNotIn('RULE-SET,EXTRA,DIRECT', config)
        self.assertNotIn('9.20.0.0/24', router_routes.direct_networks(config))
        self.assertNotIn('9.20.1.0/24', router_routes.service_networks(config))
        self.assertIn('DOMAIN-SUFFIX,ordinary.example.org,fake-ip', config)
        self.assertNotIn('DOMAIN-SUFFIX,mixed.example.org,real-ip', config)
        self.assertNotIn('rule-set:SERVICE-ORDER-0', config)

    def test_quick_speed_uses_the_same_qualified_rules_before_the_fallback(self):
        with (patch('service_routes_panel.read_services', return_value=self.services),
              patch('geodata_service_files.provider_file', return_value=(Path('extra.list'), 'ipcidr', 'text'))):
            providers, rules = quick_speed.scenario_config(self.settings, ['LOADBALANCE'])
        self.assertEqual(rules, [self.geo_rule, self.inline_rule, self.port_only_rule,
                                'DOMAIN-SUFFIX,ordinary.example.org,LOADBALANCE',
                                self.scenario_rule, 'MATCH,LOADBALANCE'])
        self.assertEqual(providers['SERVICE-ORDER-0']['payload'], ['DOMAIN-SUFFIX,mixed.example.org',
                         r'DOMAIN-REGEX,^(download|cdn)\.example\.org$', 'IP-CIDR,9.20.0.0/24,no-resolve'])
