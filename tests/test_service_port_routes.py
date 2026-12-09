import builtins
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import runpy
import sys
import tempfile
import unittest
from unittest.mock import MagicMock, Mock, patch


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
            owned = folder / 'owned.list'
            owned.write_text('+.owned.example.org\n', encoding='utf-8')
            paths = {'/etc/mihomo/rules/panel-managed-template.yaml': template, '/etc/mihomo/srv.yaml': servers}
            services = [*self.services,
                        {'name': 'Only in the chosen ordinary scenario', 'target': 'TRANSIT',
                         'quick_scenario': 'whitelist', 'domains': ['ordinary-only.example.org'],
                         'networks': ['9.20.6.0/24'], 'geo_sets': ['OWNED-GEO']}]
            profiles = {'nodes': [{'proxy': {'name': name}, 'provider_profile': {'rules': []}}
                                  for name in ('auto', 'riga')]}

            def open_fixture(path, *args, **kwargs):
                return real_open(paths.get(str(path), path), *args, **kwargs)

            def temporary_file(*, prefix, dir):
                return real_mkstemp(prefix=prefix, dir=folder)

            with (patch.dict(sys.modules, dns_panel=dns_panel),
                  patch('builtins.open', open_fixture), patch('tempfile.mkstemp', temporary_file),
                  patch('durable_io.replace', side_effect=lambda source, _: Path(source).replace(template)),
                  patch('proxy_manager.read', return_value=profiles),
                  patch('retired_routes.disable_missing'), patch('vpn_balancers.labels', return_value={}),
                  patch('service_routes_panel.read_services', return_value=services),
                  patch('routing_panel.read_settings', return_value=self.settings) as settings,
                  patch('router_routes.read_targets', return_value={}), patch('transit_mode.capture_mode', return_value='main'),
                  patch('geodata_service_files.provider_file', side_effect=lambda name: (owned, 'domain', 'text')
                        if name == 'OWNED-GEO' else (extra, 'ipcidr', 'text')),
                  patch.object(dns_panel, 'real_ip_default', return_value=False),
                  patch.object(dns_panel, 'apply_settings', side_effect=lambda text: text),
                  patch.object(network_priority, 'ROOT', folder / 'network-policy'),
                  patch.object(network_priority, 'write', side_effect=lambda path, value: path.write_bytes(value)),
                  redirect_stdout(StringIO())):
                builder = str(PANEL / 'panel' / 'build-service-routes.py')
                runpy.run_path(builder)
                config = template.read_text(encoding='utf-8')

                for route in ('CHANNEL-auto', 'CHANNEL-riga'):
                    with self.subTest(route=route):
                        settings.return_value = {**self.settings, 'main_proxy': route,
                                                 'subscription_scenario': 'subscription:' + route.removeprefix('CHANNEL-')}
                        runpy.run_path(builder)
                        profile = template.read_text(encoding='utf-8')
                        self.assertIn(self.port_only_rule, profile)
                        self.assertIn('DOMAIN-SUFFIX,ordinary.example.org,LOADBALANCE', profile)
                        self.assertNotIn('ordinary-only.example.org', profile)
                        self.assertNotIn('OWNED-GEO', profile)
                        self.assertNotIn('9.20.6.0/24', profile)
                        self.assertNotIn('BEGIN SCENARIO-SERVICE-RULES', profile)
                        self.assertNotIn('BEGIN SCENARIO-NETWORK-PRIORITY', profile)
                        self.assertEqual(settings.return_value['quick_scenario'], 'whitelist')

                settings.return_value = self.settings
                runpy.run_path(builder)
                self.assertEqual(template.read_text(encoding='utf-8'), config)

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
        self.assertIn('DOMAIN-SUFFIX,ordinary-only.example.org,fake-ip', config)
        self.assertIn('RULE-SET,OWNED-GEO,TRANSIT', config)
        self.assertIn('BEGIN SCENARIO-NETWORK-PRIORITY', config)

    def test_quick_speed_uses_the_same_qualified_rules_before_the_fallback(self):
        with (patch('service_routes_panel.read_services', return_value=self.services),
              patch('geodata_service_files.provider_file', return_value=(Path('extra.list'), 'ipcidr', 'text'))):
            providers, rules = quick_speed.scenario_config(self.settings, ['LOADBALANCE'])
        self.assertEqual(rules, [self.geo_rule, self.inline_rule, self.port_only_rule,
                                'DOMAIN-SUFFIX,ordinary.example.org,LOADBALANCE',
                                self.scenario_rule, 'MATCH,LOADBALANCE'])
        self.assertEqual(providers['SERVICE-ORDER-0']['payload'], ['DOMAIN-SUFFIX,mixed.example.org',
                         r'DOMAIN-REGEX,^(download|cdn)\.example\.org$', 'IP-CIDR,9.20.0.0/24,no-resolve'])

    def test_quick_speed_uses_structured_conditions_and_ignores_dormant_fields(self):
        from service_rule_conditions import parse

        services = [
            {'name': 'Advanced DIRECT', 'target': 'DIRECT', 'domains': ['dormant.example.test'],
             'port_matches': [{'protocol': 'udp', 'ports': '53'}],
             'conditions': parse('GEOIP,ru,no-resolve')},
            {'name': 'Advanced main', 'target': 'SELECTOR', 'quick_scenario': 'whitelist',
             'conditions': parse('OR,((GEOSITE,github),(GEOSITE,youtube))')},
            {'name': 'Inactive', 'target': 'REJECT', 'quick_scenario': 'blocked',
             'conditions': parse('DOMAIN,inactive.example.test')},
            {'name': 'Unsupported protocol', 'target': 'REJECT',
             'conditions': parse('PROTOCOL,bittorrent')},
        ]
        with (patch('service_routes_panel.read_services', return_value=services),
              patch('vpn_profile_runtime._use_bittorrent', return_value=False)):
            providers, rules = quick_speed.scenario_config(self.settings, ['LOADBALANCE'])

        self.assertEqual(providers, {})
        self.assertEqual(rules, ['GEOIP,ru,DIRECT,no-resolve',
                                 'OR,((GEOSITE,github),(GEOSITE,youtube)),LOADBALANCE', 'MATCH,LOADBALANCE'])

    def test_scenario_listener_config_uses_shared_geodata_and_enables_sniffing(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            (root / 'default_config_candidate.yaml').write_text('proxies: []\n', encoding='utf-8')
            socket_probe = MagicMock()
            socket_probe.__enter__.return_value.getsockname.return_value = ('127.0.0.1', 12345)
            process = Mock()
            process.poll.return_value = None
            rules = ['PROTOCOL,bittorrent,DIRECT', 'GEOSITE,github,REJECT', 'GEOIP,ru,DIRECT,no-resolve']
            with (patch.dict(sys.modules, dns_panel=dns_panel),
                  patch.object(quick_speed, 'ROOT', root),
                  patch('quick_speed.socket.socket', return_value=socket_probe),
                  patch('quick_speed.socket.create_connection', return_value=MagicMock()),
                  patch('quick_speed.subprocess.Popen', return_value=process) as launch,
                  patch('vpn_profile_runtime._geo_asset', side_effect=lambda name: root / 'cache' / name),
                  patch.object(Path, 'symlink_to', autospec=True) as link,
                  quick_speed.listener('scenario', ({}, rules),
                                       node_dns={'bootstrap': ['1.1.1.1'], 'servers': ['8.8.8.8']}) as port):
                self.assertEqual(port, 12345)
                config = Path(launch.call_args.args[0][-1])
                result = config.read_text(encoding='utf-8')
                home = config.parent
            self.assertIn('geodata-mode: true', result)
            self.assertIn('sniffer:\n', result.replace(' # SUBSCRIPTION PROFILE OPTION', ''))
            self.assertIn('bittorrent: true', result)
            self.assertIn('"default-nameserver": ["1.1.1.1"]', result)
            self.assertEqual({value.args for value in link.call_args_list},
                             {(home / name, root / 'cache' / name) for name in ('GeoIP.dat', 'GeoSite.dat')})
