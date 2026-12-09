from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / 'vendor' / 'panel'
sys.path.insert(0, str(PANEL / 'panel'))

import dns_panel
import configuration_draft
import network_priority
import provider_priority
import quick_scenarios
import router_routes
import routing_panel
import transit_mode
import vpn_profile_runtime


SETTINGS = {'main_proxy': 'CHANNEL-profile', 'quick_scenario': 'blocked', 'services_enabled': True,
            'subscription_scenario': 'subscription:profile'}
MODEL = {'rules': ['GEOIP,ru,DIRECT,no-resolve', 'SRC-PORT,50000,PROFILE-OUT-2',
                   'DOMAIN-SUFFIX,blocked.example,REJECT', 'MATCH,PROFILE-POOL'], 'bittorrent_positions': [0]}
NODE = {'proxy': {'name': 'profile'}, 'provider_profile': MODEL}
DB = {'nodes': [NODE, {'proxy': {'name': 'ordinary'}}]}


def egress(_node, target):
    return {'name': 'profile-egress-' + target, 'type': 'socks5', 'server': '127.0.0.1', 'port': 18600}


class ProviderPriorityTests(unittest.TestCase):
    def test_only_directly_selected_profile_enables_main_capture_and_real_ip(self):
        for route in ['LOADBALANCE', 'BAL-branch', 'CHANNEL-ordinary']:
            self.assertIsNone(provider_priority.active_profile({'main_proxy': route}, DB))
        self.assertIs(provider_priority.active_profile(SETTINGS, DB), NODE)
        ordinary = {key: value for key, value in SETTINGS.items() if key != 'subscription_scenario'}
        self.assertIsNone(provider_priority.active_profile(ordinary, DB))
        self.assertIs(provider_priority.profile_for_route(ordinary['main_proxy'], DB), NODE)
        self.assertEqual(provider_priority.primary_scenario(ordinary, DB), 'blocked')
        dotted = {**NODE, 'proxy': {'name': 'name.with.dots'}}
        self.assertIs(provider_priority.active_profile(
            {'main_proxy': 'CHANNEL-name-with-dots', 'subscription_scenario': 'subscription:name.with.dots'},
            {'nodes': [dotted]}), dotted)
        with (patch('routing_panel.read_settings', return_value=SETTINGS),
              patch('proxy_manager.read', return_value=DB)):
            self.assertEqual(transit_mode.capture_mode(check_networks=False), 'main')
            self.assertTrue(dns_panel.real_ip_default())
            self.assertTrue(dns_panel.tunnel_mode())

    def test_selects_optional_profile_and_returns_to_ordinary_scenario_on_the_same_route(self):
        stored = {key: value for key, value in SETTINGS.items() if key != 'subscription_scenario'}
        with (patch('routing_panel.read_settings', side_effect=lambda: dict(stored)),
              patch('routing_panel.write_settings', side_effect=stored.update) as write,
              patch('proxy_manager.read', return_value=DB),
              patch('quick_scenarios.prepare_blocked'),
              patch.object(vpn_profile_runtime, 'prepare_scenario_geoip') as prepare):
            callback = lambda _: None
            quick_scenarios.stage('subscription:profile', callback)
            prepare.assert_called_once_with(NODE, callback)
            self.assertEqual(routing_panel.normalize_settings(stored), SETTINGS)
            self.assertEqual(provider_priority.primary_scenario(stored), 'subscription:profile')
            self.assertEqual(stored['main_proxy'], 'CHANNEL-profile')
            with self.assertRaises(ValueError):
                quick_scenarios.stage('subscription:ordinary', lambda _: None)
            quick_scenarios.stage('blocked', lambda _: None)
            replacement = write.call_args.args[0]
            self.assertEqual(replacement['main_proxy'], stored['main_proxy'])
            self.assertNotIn('subscription_scenario', replacement)
            self.assertEqual(provider_priority.primary_scenario(replacement), 'blocked')

    def test_geoip_preparation_error_keeps_previous_scenario_selection(self):
        ordinary = {key: value for key, value in SETTINGS.items() if key != 'subscription_scenario'}
        with (patch('routing_panel.read_settings', side_effect=lambda: dict(ordinary)),
              patch('routing_panel.write_settings') as write,
              patch('proxy_manager.read', return_value=DB),
              patch.object(vpn_profile_runtime, 'prepare_scenario_geoip', side_effect=ValueError('GeoIP unavailable'))):
            with self.assertRaisesRegex(ValueError, 'GeoIP unavailable'):
                quick_scenarios.stage('subscription:profile', lambda _: None)
            write.assert_not_called()

    def test_manual_rules_precede_provider_rules_and_profile_uses_exact_egress(self):
        source = (PANEL / 'default-config.yaml').read_text(encoding='utf-8')
        source = source.replace('rules:\n', 'rules:\n  # BEGIN CLIENT-POLICY\n'
                                '  - SRC-IP-CIDR,192.0.2.1/32,DIRECT\n  # END CLIENT-POLICY\n')
        source = source.replace('  # END SERVICE-ROUTES', '  - DOMAIN,ordinary.example,SELECTOR\n'
                                '  # END SERVICE-ROUTES')
        source = source.replace('  # BEGIN SERVICE-ROUTES', '  # BEGIN NETWORK-PRIORITY\n'
                                '  - IP-CIDR,203.0.113.0/24,REJECT,no-resolve\n'
                                '  # END NETWORK-PRIORITY\n  # BEGIN SERVICE-ROUTES')
        source += 'sniffer:\n  enable: true\n  bittorrent: false\n'
        with (patch('proxy_manager.read', return_value=DB),
              patch.object(vpn_profile_runtime, 'profile_model', return_value=MODEL, create=True),
              patch.object(vpn_profile_runtime, 'priority_proxy', side_effect=egress) as make_egress,
              patch.object(vpn_profile_runtime, '_use_bittorrent', return_value=True),
              patch.object(vpn_profile_runtime, 'compile_provider_geoip', side_effect=lambda rules, _: (rules, {})),
              patch.object(vpn_profile_runtime, '_geo_asset', return_value=vpn_profile_runtime.ROOT.parent / 'GeoIP.dat')):
            config = quick_scenarios.compose(source, SETTINGS)
            self.assertEqual(quick_scenarios.compose(config, SETTINGS), config)
            restored = quick_scenarios.compose(config, {**SETTINGS, 'main_proxy': 'LOADBALANCE'})
            self.assertEqual(restored, quick_scenarios.compose(source, {**SETTINGS, 'main_proxy': 'LOADBALANCE'}))

        ordered = ['SRC-IP-CIDR,192.0.2.1/32,DIRECT', 'IP-CIDR,203.0.113.0/24,REJECT,no-resolve',
                   'DOMAIN,ordinary.example,SELECTOR', 'PROTOCOL,bittorrent,TRANSIT',
                   'GEOIP,ru,TRANSIT,no-resolve', 'SRC-PORT,50000,profile-egress-PROFILE-OUT-2',
                   'DOMAIN-SUFFIX,blocked.example,REJECT',
                   'RULE-SET,TELEGRAM-IP,SELECTOR', 'MATCH,profile-egress-PROFILE-POOL']
        positions = [config.index(rule) for rule in ordered]
        self.assertEqual(positions, sorted(positions))
        self.assertEqual({call.args[1] for call in make_egress.call_args_list}, {'PROFILE-OUT-2', 'PROFILE-POOL'})
        self.assertNotIn('profile-egress-DIRECT', config)
        self.assertIn('geodata-mode: true', config)
        self.assertIn('  bittorrent: true', config)
        self.assertNotIn('\n  - MATCH,DIRECT', config)

    def test_provider_direct_fallback_uses_native_transit_without_a_proxy(self):
        profile = {'rules': ['DOMAIN,blocked.example,REJECT'], 'default_target': 'DIRECT'}
        saved = {**NODE, 'provider_profile': profile}
        with patch.object(vpn_profile_runtime, 'priority_proxy') as make_egress:
            rules, proxies, fallback = provider_priority.priority_rules(saved, SETTINGS['main_proxy'])

        self.assertEqual(rules, ['DOMAIN,blocked.example,REJECT'])
        self.assertEqual(proxies, [])
        self.assertEqual(fallback, 'MATCH,TRANSIT')
        make_egress.assert_not_called()

    def test_selected_profile_suspends_saved_native_fallback_and_fake_ip_override(self):
        source = (PANEL / 'default-config.yaml').read_text(encoding='utf-8')
        ordinary = {**SETTINGS, 'main_proxy': 'LOADBALANCE', 'quick_scenario': 'scenario-1',
                    'scenario_profiles': {'scenario-1': {'base': 'outside-ru',
                                                        'fallback': 'REJECT', 'dns': {'fake_ip': True}}}}
        auto, riga = ({'proxy': {'name': name}, 'provider_profile': {'rules': []}} for name in ('auto', 'riga'))
        common = {'name': 'shared', 'domains': ['shared.example']}
        owned = {'name': 'ordinary', 'quick_scenario': 'scenario-1', 'domains': ['ordinary.example']}
        shared = [common, owned]
        db = {'nodes': [auto, riga]}

        with (patch('proxy_manager.read', return_value=db),
              patch.object(provider_priority, 'priority_rules', side_effect=lambda node, route:
                           ([f'DOMAIN,{node["proxy"]["name"]}.profile,REJECT'], [], f'MATCH,{route}'))):
            native = quick_scenarios.compose(source, ordinary)
            self.assertIn('DOMAIN-SUFFIX,ru,TRANSIT', native)
            self.assertIn('MATCH,REJECT', native)
            self.assertIn('MATCH,fake-ip', native)
            self.assertEqual(quick_scenarios.service_rows(shared, {**ordinary, 'outside_ru_geodata': True}), shared)
            compiled = native
            for name in ('auto', 'riga'):
                settings = {**ordinary, 'main_proxy': 'CHANNEL-' + name, 'outside_ru_geodata': True,
                            'subscription_scenario': 'subscription:' + name}
                compiled = quick_scenarios.compose(compiled, settings)
                self.assertEqual(quick_scenarios.service_rows(shared, settings), [common])
                self.assertEqual(quick_scenarios.service_rows(shared, settings, scenario='scenario-1'), shared)
                self.assertEqual(settings['quick_scenario'], 'scenario-1')
                self.assertIn(f'DOMAIN,{name}.profile,REJECT', compiled)
                self.assertNotIn(quick_scenarios.RULES[0], compiled)
                self.assertNotIn(quick_scenarios.DNS[0], compiled)
                self.assertNotIn('DOMAIN-SUFFIX,ru,TRANSIT', compiled)
                self.assertNotIn('MATCH,REJECT', compiled)
                self.assertIn('RULE-SET,RU-BLOCKED,SELECTOR', compiled)
            self.assertNotIn('DOMAIN,auto.profile', compiled)
            self.assertEqual(quick_scenarios.compose(compiled, ordinary), native)
            self.assertEqual(quick_scenarios.compose(compiled, {**ordinary, 'main_proxy': 'CHANNEL-riga'}), native)

    def test_shared_direct_network_is_a_lower_priority_core_match_while_active(self):
        rows = [{'name': 'Ordinary direct', 'target': 'DIRECT', 'networks': ['9.20.0.0/24']}]
        with tempfile.TemporaryDirectory() as folder, \
             patch('proxy_manager.read', return_value=DB), \
             patch('routing_panel.read_settings', return_value=SETTINGS) as settings, \
             patch('service_routes_panel.read_services', return_value=rows), \
             patch('router_routes.read_targets', return_value={}), \
             patch('vpn_balancers.labels', return_value={}), \
             patch.object(network_priority, 'ROOT', Path(folder)), \
             patch.object(network_priority, 'write', side_effect=lambda path, value: path.write_bytes(value)):
            config = network_priority.apply('rule-providers:\nrules:\n  - MATCH,DIRECT\n')
            self.assertIn(',DIRECT,no-resolve', config)
            self.assertEqual(router_routes.direct_networks(config), set())
            settings.return_value = {**SETTINGS, 'main_proxy': 'LOADBALANCE'}
            config = network_priority.apply(config)
            self.assertNotIn(',DIRECT,no-resolve', config)
            self.assertEqual(router_routes.direct_networks(config), {'9.20.0.0/24'})

    def test_subscription_mrs_provider_is_scoped_to_the_active_profile(self):
        source = (PANEL / 'default-config.yaml').read_text(encoding='utf-8')
        rule = 'GEOSITE,youtube,profile-egress-PROFILE-POOL'
        provider = {'type': 'file', 'format': 'mrs', 'behavior': 'domain', 'path': '/etc/mihomo/youtube.mrs'}
        with (patch.object(provider_priority, 'active_profile', return_value=NODE) as active,
              patch.object(provider_priority, 'priority_rules', return_value=([rule], [], 'MATCH,DIRECT')),
              patch.object(vpn_profile_runtime, '_geo_asset', return_value=Path('GeoSite.dat')) as geo_asset,
              patch.object(vpn_profile_runtime, '_binary', return_value='mihomo'),
              patch('profile_geosite.export', return_value={'youtube': {'PROFILE-SITE-YOUTUBE': provider}})):
            config = provider_priority.compose(source, SETTINGS)
            self.assertIn('RULE-SET,PROFILE-SITE-YOUTUBE,profile-egress-PROFILE-POOL', config)
            self.assertIn('"PROFILE-SITE-YOUTUBE":', config)
            self.assertNotIn(rule, config)
            geo_asset.assert_called_once_with('GeoSite.dat')
            self.assertEqual(provider_priority.compose(config, SETTINGS), config)
            active.return_value = None
            self.assertEqual(provider_priority.compose(config, SETTINGS), source)

    def test_route_change_rebuilds_only_when_it_leaves_an_explicit_profile_scenario(self):
        for before, after, options in (('LOADBALANCE', 'CHANNEL-profile', {}),
                                       ('CHANNEL-profile', 'LOADBALANCE', {'rebuild': True})):
            with (self.subTest(before=before, after=after),
                  patch('configuration_draft.staging', return_value=False),
                  patch('proxy_manager.read', return_value=DB),
                  patch.object(routing_panel, 'global_info', return_value={'now': before}),
                  patch.object(routing_panel, 'available_main_routes', return_value=[before, after]),
                  patch.object(routing_panel, 'read_settings', return_value={**SETTINGS, 'main_proxy': before}),
                  patch.object(routing_panel, 'SETTINGS', '/unused/routing-settings.json'),
                  patch.object(routing_panel, 'write_settings') as write,
                  patch.object(routing_panel, 'set_global_proxy') as select,
                  patch.object(vpn_profile_runtime, 'ensure_primary'),
                  patch.object(routing_panel, 'apply_services', return_value='Applied.') as apply):
                routing_panel.handle_routing_action({'main_proxy': [after]})
                select.assert_called_once_with(after)
                apply.assert_called_once_with(**options)
                self.assertNotIn('subscription_scenario', write.call_args.args[0])

    def test_user_route_pick_stages_its_scenario_and_allows_a_manual_override(self):
        from manage_ru_blocked import execute_queued_action

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            rules = root / 'rules'
            rules.mkdir()
            path = rules / 'routing-settings.json'
            path.write_text('{"main_proxy":"LOADBALANCE","quick_scenario":"blocked"}', encoding='utf-8')
            info = {'now': 'LOADBALANCE', 'all': ['LOADBALANCE', 'CHANNEL-profile', 'CHANNEL-ordinary']}
            with (patch.object(configuration_draft, 'ROOT', root),
                  patch('durable_io.write', side_effect=Path.write_bytes),
                  patch.object(routing_panel, 'BASE', rules),
                  patch.object(routing_panel, 'SETTINGS', path),
                  patch.object(routing_panel, 'global_info', return_value=info),
                  patch('proxy_manager.read', return_value=DB),
                  patch.object(vpn_profile_runtime, 'prepare_scenario_geoip') as prepare):
                def select_route(route):
                    return configuration_draft.stage(f'action=routing_save&main_proxy={route}', execute_queued_action)

                selected = select_route('CHANNEL-profile')
                self.assertEqual(selected['scenario'], 'subscription:profile')
                prepare.assert_called_once_with(NODE)
                self.assertEqual(routing_panel.read_settings()['main_proxy'], 'LOADBALANCE')
                execute_queued_action({'path': '/action', 'body': 'action=quick_scenario&scenario=all'})
                manual = select_route('CHANNEL-profile')
                self.assertEqual(manual['scenario'], 'all')
                with configuration_draft.preview():
                    self.assertEqual(routing_panel.read_settings()['main_proxy'], 'CHANNEL-profile')
                plain = select_route('CHANNEL-ordinary')
                self.assertEqual(plain['scenario'], 'all')
                prepare.assert_called_once()

    def test_user_route_pick_rebuilds_when_replacing_one_profile_scenario_with_another(self):
        other = {**NODE, 'proxy': {'name': 'other'}}
        settings = {'main_proxy': 'CHANNEL-profile', 'quick_scenario': 'blocked',
                    'services_enabled': True, 'subscription_scenario': 'subscription:profile'}
        with (patch('configuration_draft.staging', return_value=False),
              patch('proxy_manager.read', return_value={'nodes': [NODE, other]}),
              patch.object(routing_panel, 'global_info', return_value={'now': 'CHANNEL-profile',
                           'all': ['CHANNEL-profile', 'CHANNEL-other']}),
              patch.object(routing_panel, 'read_settings', return_value=settings),
              patch.object(routing_panel, 'SETTINGS', '/unused/routing-settings.json'),
              patch.object(routing_panel, 'write_settings') as write,
              patch.object(routing_panel, 'set_global_proxy') as select,
              patch.object(vpn_profile_runtime, 'ensure_primary') as ensure,
              patch.object(routing_panel, 'apply_services', return_value='Applied.') as apply):
            routing_panel.handle_routing_action({'main_proxy': ['CHANNEL-other']}, select_connection_scenario=True)
        expected = {**settings, 'main_proxy': 'CHANNEL-other', 'subscription_scenario': 'subscription:other'}
        write.assert_called_once_with(expected)
        ensure.assert_called_once_with(expected)
        select.assert_called_once_with('CHANNEL-other')
        apply.assert_called_once_with(rebuild=True)
