import json
from pathlib import Path
import struct
import sys
import time
import unittest
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from threading import Event
from unittest.mock import Mock, patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import dns_forwarder
import dns_panel
from dns_groups import fake_ip_policy, matching_groups
from ui_i18n import LANGUAGE


def server(name, *, zones=None, enabled=True):
    row = {'id': name, 'name': name, 'address': '192.0.2.1', 'route': 'DIRECT', 'enabled': enabled}
    if zones is not None:
        row['zones'] = zones
    return row


def group(name, addresses, *, zones=(), route='DIRECT', mode='serial', fake_ip=None):
    return {'id': name, 'name': name, 'addresses': addresses, 'route': route, 'mode': mode,
            'zones': list(zones), 'enabled': True, 'fake_ip': fake_ip}


def query():
    return struct.pack('!6H', 23, 0x100, 1, 0, 0, 0) + bytes.fromhex('076578616d706c6504746573740000010001')


class DnsServerZonesTests(unittest.TestCase):
    def test_dns_probe_distinguishes_system_labels_and_user_names(self):
        domain = 'example.test'
        owner = {'id': 'owner', 'name': 'Основной маршрут'}
        reply = {'status': 'NOERROR', 'records': [{'type': 'A', 'value': '198.18.0.10'}]}
        settings = {'servers': [server('DNS контейнера')]}

        def exchange(address, *args, **kwargs):
            if address == '172.31.41.1':
                raise TimeoutError('No response')
            return reply

        with TemporaryDirectory() as tmp, \
                patch.object(dns_panel, 'ROOT', Path(tmp)), \
                patch.object(dns_panel, 'read_settings', return_value=settings), \
                patch.object(dns_panel, 'exchange', side_effect=exchange), \
                patch('service_routes_panel.read_services', return_value=[owner]), \
                patch('quick_scenarios.service_rows', return_value=[owner]), \
                patch('service_routes_panel.effective_domain_rules', return_value={domain: owner}):
            container, router, custom = dns_panel.probe({'domain': [domain]})['results']

        self.assertEqual((container['server'], container['server_builtin']), ('DNS контейнера', True))
        self.assertEqual((container['via'], container['via_name'], container['status']),
                         (owner['name'], True, 'FakeIP'))
        self.assertIn('service_id=owner', container['via_url'])
        self.assertEqual((router['server'], router['server_builtin'], router['error']),
                         ('DNS RouterOS', True, 'No response'))
        self.assertEqual((custom['server'], custom['server_builtin']), ('DNS контейнера — 192.0.2.1', False))
        self.assertNotIn('via_name', custom)

    def test_explicit_groups_respect_display_order_and_exact_names(self):
        catchall = group('default', ['192.0.2.1'], fake_ip=False)
        scoped = group('exact', ['192.0.2.2'], zones=['full:example.test'], fake_ip=True)
        self.assertEqual(matching_groups([catchall, scoped], 'EXAMPLE.TEST.'), [catchall, scoped])
        self.assertEqual(matching_groups([scoped, catchall], 'sub.example.test'), [catchall])
        self.assertEqual(fake_ip_policy([catchall, scoped], True), ([], False))
        self.assertEqual(fake_ip_policy([scoped, catchall], True), ([('DOMAIN', 'example.test', True)], False))

    def test_serial_groups_continue_only_on_failure_and_preserve_name_error(self):
        request = query()
        name_error = dns_forwarder.failure(request, 3)
        groups = [group('first', ['192.0.2.1', '192.0.2.2']), group('second', ['192.0.2.3']),
                  group('ignored', ['192.0.2.4'])]
        with patch.object(dns_forwarder, 'exchange', side_effect=[
                TimeoutError(), dns_forwarder.failure(request), name_error]) as exchange:
            answer = dns_forwarder._group_resolve(groups, (request, 'example.test', 1, ()), time.monotonic() + 4)
        self.assertEqual(answer, name_error)
        self.assertEqual([call.args[0] for call in exchange.call_args_list], [
            '192.0.2.1', '192.0.2.2', '192.0.2.3'])

    def test_parallel_group_accepts_first_valid_reply(self):
        started = Event()
        finish = Event()

        def resolver(address, timeout):
            if address == 'slow':
                started.set()
                finish.wait(timeout)
                return b'slow'
            self.assertTrue(started.wait(timeout))
            return b'fast'

        try:
            self.assertEqual(dns_forwarder._parallel_group(resolver, ['slow', 'fast'], time.monotonic() + 2), b'fast')
            self.assertFalse(finish.is_set())
        finally:
            finish.set()

    def test_profile_dns_inherits_named_proxy_and_missing_listener_fails_closed(self):
        request = query()
        groups = [group('profile', ['192.0.2.1'], route='INHERIT')]
        process = SimpleNamespace(poll=lambda: None)
        instance = SimpleNamespace(model={'rules': ['MATCH,PROFILE-OUT-2']}, dns_group_ports={}, stopped=Event(),
                                   process=process)
        dns_query = (request, 'example.test', 1, ())
        with patch.object(dns_forwarder, 'exchange', return_value=dns_forwarder.failure(request, 3)) as exchange:
            self.assertIsNone(dns_forwarder._group_resolve(groups, dns_query, time.monotonic() + 1, instance=instance))
            exchange.assert_not_called()
            instance.dns_group_ports = {'PROFILE-OUT-2': 18605}
            result = dns_forwarder._group_resolve(groups, dns_query, time.monotonic() + 1, instance=instance)
        self.assertEqual(result, dns_forwarder.failure(request, 3))
        self.assertEqual(exchange.call_args.kwargs['listener_port'], 18605)

    def test_scoped_group_uses_shared_dns_only_for_unmatched_name(self):
        request = query()
        scoped = dns_panel.normalize({'version': 3, 'fake_ip': False,
                                     'groups': [group('scoped', ['192.0.2.1'], zones=['inside.test'])]})
        shared = dns_panel.normalize({'version': 2, 'fake_ip': False, 'servers': [server('shared')]})
        with patch.object(dns_forwarder, 'read_settings', return_value=shared) as read, \
                patch.object(dns_forwarder, '_group_resolve', return_value=None) as result:
            dns_forwarder._resolve_groups(request, 'example.test', 1, scoped, time.monotonic() + 1, None, None)
            self.assertEqual(result.call_args.args[0][0]['name'], 'shared')
            read.assert_called_once_with(shared=True)
            read.reset_mock()
            dns_forwarder._resolve_groups(request, 'inside.test', 1, scoped, time.monotonic() + 1, None, None)
            self.assertEqual(result.call_args.args[0][0]['name'], 'scoped')
            read.assert_not_called()

    def test_scoped_servers_are_selected_by_longest_zone_and_row_order(self):
        default = server('default')
        regional = server('regional', zones=['ru'])
        first = server('first', zones=['company.ru'])
        backup = server('backup', zones=['company.ru'])
        disabled = server('ignored', zones=['example.company.ru'], enabled=False)
        settings = {'servers': [regional, default, first, disabled, backup]}
        self.assertEqual(dns_forwarder.upstreams(settings, 'example.company.ru'), [first, backup])
        self.assertEqual(dns_forwarder.upstreams(settings, 'ru'), [regional])
        self.assertEqual(dns_forwarder.upstreams(settings, 'notcompany.ru'), [regional])
        self.assertEqual(dns_forwarder.upstreams(settings, 'company.ru.example'), [default])

    def test_form_normalizes_suffixes_and_keeps_zone_servers_out_of_bootstrap(self):
        rows = [server('regional', zones=['.RU', '+.su', 'рф', 'ru']), server('default')]
        rows[0]['address'] = '192.0.2.2'
        with patch.object(dns_panel, 'route_ports', return_value={'SELECTOR': 11080}):
            settings = dns_panel.parse_settings({'servers': [json.dumps(rows)]})
        self.assertEqual(settings['servers'][0]['zones'], ['ru', 'su', 'xn--p1ai'])
        self.assertEqual(dns_panel.bootstrap_servers(settings), ['192.0.2.1'])
        for invalid in [['https://example.test'], [''], 'com', [None]]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                dns_panel.parse_zones(invalid)

    def test_candidate_maps_zones_to_forwarder_and_restores_policy_when_cleared(self):
        base = ('dns:\n  nameserver-policy:\n'
                '    # SERVICE REJECT DNS nameserver-policy BEGIN\n'
                '    "rule-set:blocked": "rcode://name_error"\n'
                '    # SERVICE REJECT DNS nameserver-policy END\n'
                '    "rule-set:legacy": "1.1.1.1"\n')
        rows = [server('regional', zones=['ru', 'su']), server('ignored', zones=['test'], enabled=False)]
        applied = dns_panel.with_server_zones(base, rows)
        self.assertIn('"+.ru": "tcp://127.0.0.1:1054"', applied)
        self.assertLess(applied.index('rule-set:blocked'), applied.index('+.ru'))
        self.assertLess(applied.index('+.su'), applied.index('rule-set:legacy'))
        self.assertNotIn('+.test', applied)
        self.assertEqual(dns_panel.with_server_zones(applied, rows), applied)
        self.assertEqual(dns_panel.with_server_zones(applied, []), base)

    def test_selected_profile_replaces_client_and_direct_resolvers_and_can_switch_back(self):
        native = {"fake_ip": False, "servers": [{**server("native", zones=["old.example"]), "address": "192.0.2.3"}]}
        routing = {"main_proxy": "CHANNEL-Plan-VPN", "subscription_scenario": "subscription:Plan VPN",
                   "quick_scenario": "whitelist", "services_enabled": True,
                   "whitelist_node_dns": {"bootstrap": ["192.0.2.4"], "servers": ["192.0.2.4"]},
                   "scenario_profiles": {"whitelist": {"dns": native}}}
        db = {"nodes": [{"proxy": {"name": "Plan VPN", "port": 18600},
                         "provider_profile": {"dns": {"enable": True}}}]}
        values = {"fake_ip": False, "servers": [server("shared", zones=["example.test"]), server("default")]}
        base = (Path(dns_panel.__file__).resolve().parents[1] / "default-config.yaml").read_text(encoding="utf-8")
        base = base.replace("  nameserver-policy:\n", '  nameserver-policy:\n    "+.local.test": "tcp://127.0.0.1:1054"\n'
                            '    "rule-set:RU-BLOCKED-LOCAL,RU-BLOCKED": "https://old.example/dns-query"\n', 1)
        base = base.replace("  enhanced-mode: fake-ip\n", "  enhanced-mode: fake-ip\n  use-hosts: true\n"
                            "  direct-nameserver: [192.0.2.2]\n  direct-nameserver-follow-policy: false\n", 1)

        with patch("routing_panel.read_settings", return_value=routing), \
                patch("proxy_manager.read", return_value=db), \
                patch("transit_mode.capture_mode", return_value="main"), \
                patch("transit_mode.sniffer_active", return_value=False), \
                patch("service_routes_panel.read_services", return_value=[]), \
                patch("local_dns_zones.configure", side_effect=lambda text: text), \
                patch.object(dns_panel, "read_settings", side_effect=lambda *, shared=False: values if shared else native), \
                patch.object(dns_panel, "with_probe_listener", side_effect=lambda text: text), \
                patch.object(dns_panel, "SETTINGS", Path(__file__)):
            delegated = dns_panel.apply_settings(base)
            self.assertEqual(dns_panel.list_values(delegated, "direct-nameserver"), ["udp://127.0.0.1:11400"])
            self.assertEqual(dns_panel.list_values(delegated, "nameserver"), ["udp://127.0.0.1:11400"])
            self.assertEqual(dns_panel.list_values(delegated, "proxy-server-nameserver"), ["192.0.2.1"])
            self.assertEqual(delegated.count("\n  direct-nameserver-follow-policy:"), 1)
            self.assertIn("  direct-nameserver-follow-policy: true\n", delegated)
            self.assertIn("  use-hosts: true\n", delegated)
            self.assertIn('"+.local.test": "tcp://127.0.0.1:1054"', delegated)
            self.assertNotIn('"+.example.test": "tcp://127.0.0.1:1054"', delegated)
            self.assertNotRegex(delegated, r'(?m)^    ["\']rule-set:RU-BLOCKED')
            self.assertEqual(dns_panel.apply_settings(delegated), delegated)

            routing["main_proxy"] = "LOADBALANCE"
            restored = dns_panel.apply_settings(delegated)
            self.assertEqual(dns_panel.list_values(restored, "direct-nameserver"), ["tcp://127.0.0.1:1054"])
            self.assertEqual(dns_panel.list_values(restored, "nameserver"), ["tcp://127.0.0.1:1054"])
            self.assertIn('"+.old.example": "tcp://127.0.0.1:1054"', restored)
            self.assertIn('    "rule-set:RU-BLOCKED-LOCAL,RU-BLOCKED": "https://old.example/dns-query"', restored)
            self.assertIn("  direct-nameserver-follow-policy: false\n", restored)
            self.assertNotIn("udp://127.0.0.1:11400", restored)

    def test_profile_direct_dns_works_before_saving_main_dns_settings(self):
        route = {"main_proxy": "CHANNEL-Plan-VPN", "subscription_scenario": "subscription:Plan VPN",
                 "quick_scenario": "blocked", "services_enabled": True}
        profile = {"proxy": {"name": "Plan VPN", "port": 18601}, "provider_profile": {"dns": {"enable": True}}}
        base = (Path(dns_panel.__file__).resolve().parents[1] / "default-config.yaml").read_text(encoding="utf-8")
        with patch("routing_panel.read_settings", return_value=route), \
                patch("proxy_manager.read", return_value={"nodes": [profile]}), \
                patch("transit_mode.capture_mode", return_value="main"), \
                patch("transit_mode.sniffer_active", return_value=False), \
                patch("local_dns_zones.configure", side_effect=lambda text: text, create=True), \
                patch.object(dns_panel, "with_probe_listener", side_effect=lambda text: text), \
                patch.object(dns_panel, "SETTINGS", Path(__file__).with_suffix(".unsaved")):
            applied = dns_panel.apply_settings(base)
            profile["provider_profile"]["dns"]["enable"] = False
            without_dns = dns_panel.apply_settings(applied)

        self.assertEqual(dns_panel.list_values(applied, "direct-nameserver"), ["udp://127.0.0.1:11401"])
        self.assertEqual(dns_panel.list_values(applied, "nameserver"), ["udp://127.0.0.1:11401"])
        self.assertEqual(dns_panel.list_values(without_dns, "nameserver"), dns_panel.list_values(base, "nameserver"))
        self.assertEqual(dns_panel.settings_from_template(applied), dns_panel.settings_from_template(base))
        self.assertEqual(dns_panel.list_values(without_dns, "direct-nameserver"), dns_panel.list_values(base, "direct-nameserver"))
        self.assertNotIn("direct-nameserver-follow-policy: true", without_dns)

    def test_tab_shows_selected_profile_and_shared_groups_in_one_dns_table(self):
        routing = {"main_proxy": "CHANNEL-Plan-VPN", "subscription_scenario": "subscription:Plan VPN",
                   "quick_scenario": "blocked"}
        current = {"proxy": {"name": "Plan VPN"}, "source_label": "Plan VPN <current>",
                   "provider_profile": {"dns": {"enable": True, "nameserver": ["https://8.8.8.8/dns-query#PROFILE-POOL"],
                                                "nameserver-policy": {"+.ru": ["77.88.8.8", "77.88.8.1#PROFILE-OUT-1"]}},
                                        "proxies": {"Regional <relay>": {"name": "PROFILE-OUT-1"}}},
                   "provider_scenario": {"dns": [
                       {"match": "+.ru", "address": "77.88.8.8", "enabled": True},
                       {"match": "+.ru", "address": "77.88.8.1#outbound:Regional <relay>", "enabled": True},
                       {"match": "+.ru", "address": "77.88.8.2#outbound:Regional <relay>", "enabled": False},
                       {"match": "", "address": "https://8.8.8.8/dns-query#PROFILE-POOL", "enabled": True},
                   ]}}
        shared = {"fake_ip": True, "servers": [{**server("shared"), "address": "192.0.2.2"}]}
        applied = {"main_proxy": routing["main_proxy"], "quick_scenario": "blocked"}
        token = LANGUAGE.set("ru")
        try:
            with patch("routing_panel.read_settings", side_effect=[routing, applied]), \
                    patch("proxy_manager.read", return_value={"nodes": [current]}), \
                    patch("local_dns_zones.render", return_value=""), \
                    patch.object(dns_panel, "route_choices", return_value=["DIRECT"]), \
                    patch.object(dns_panel, "read_settings", return_value=shared):
                result = dns_panel.render()
        finally:
            LANGUAGE.reset(token)

        raw_seed = result.split('id="dns-table-data">', 1)[1].split("</script>", 1)[0]
        self.assertNotIn("<", raw_seed)
        seed = json.loads(raw_seed)
        profile_groups = seed["sceneGroups"]
        self.assertIn('<details class="panel panel-spoiler dns-table-panel"><summary>DNS-группы</summary>'
                      '<form method="post" action="/action" id="dns-table-form">', result)
        self.assertEqual(result.count('<table class="dns-servers-table">'), 1)
        self.assertIn('<th class="dns-scenario">Сценарий</th><th class="dns-route">Маршрут</th><th>FakeIP</th>', result)
        self.assertNotIn("<th>Зоны</th>", result)
        self.assertNotIn("<th>Режим</th>", result)
        self.assertIn("Plan VPN <current> · После применения", profile_groups[0]["scenario_name"])
        self.assertIn("tab=vpn&profile_scenario=Plan+VPN&scenario_embed=1&return_tab=dns", profile_groups[0]["scenario_href"])
        self.assertTrue(profile_groups[0]["scenario_revision"])
        self.assertEqual([(group["addresses"], group["zones"], group["display_route"], group["enabled"])
                          for group in profile_groups], [
            (["77.88.8.8"], ["ru"], "Напрямую (DIRECT)", True),
            (["77.88.8.1"], ["ru"], "Regional <relay>", True),
            (["77.88.8.2"], ["ru"], "Regional <relay>", False),
            (["https://8.8.8.8/dns-query"], [], "Пул профиля", True),
        ])
        self.assertEqual(seed["groups"][0]["addresses"], ["192.0.2.2"])
        self.assertIn('name="fake_ip" value="1" checked> <span data-dns-fake-label>FakeIP (общая настройка)</span>',
                      result)

    def test_wizard_loads_scenario_dns_from_the_current_draft(self):
        from manage_ru_blocked import Handler

        scenario = "scenario-1"
        scoped = group("scenario", ["192.0.2.9"])
        shared = group("shared", ["192.0.2.12"])
        settings = {"quick_scenario": scenario, "scenario_profiles": {scenario: {
            "name": "Office", "dns": {"version": 3, "groups": [scoped]},
        }}}
        handler = Handler.__new__(Handler)
        handler.path = "/api/quick-setup/dns-groups"
        handler.headers = {"Cookie": "ui_language=ru"}
        handler.send_json = Mock()
        token = LANGUAGE.set("ru")
        try:
            with patch.dict(sys.modules, dns_panel=dns_panel), \
                    patch("routing_panel.read_settings", return_value=settings), \
                    patch("local_dns_zones.render", return_value=""), \
                    patch.object(dns_panel, "route_choices", return_value=["DIRECT"]), \
                    patch.object(dns_panel, "read_settings", return_value={"fake_ip": True, "groups": [shared]}) as read:
                wizard = dns_panel.render(wizard=True)
                handler.do_GET()
                read.assert_called_once_with(shared=True)
                settings["quick_scenario"] = "custom"
                handler.do_GET()
        finally:
            LANGUAGE.reset(token)

        seed = json.loads(wizard.split('id="dns-table-data">', 1)[1].split("</script>", 1)[0])
        self.assertIn('<details class="panel panel-spoiler dns-table-panel" open><summary>DNS-группы</summary>', wizard)
        self.assertEqual(seed["groups"], [shared])
        self.assertEqual(seed["sceneGroups"], [])
        self.assertEqual([call.args[0]["groups"] for call in handler.send_json.call_args_list], [
            [{**scoped, "scenario_name": "Office", "scenario_href": "/?tab=scenarios&edit=scenario-1"}], [],
        ])

    def test_wizard_and_scenario_dns_keep_visible_editor_forms(self):
        from dns_table_ui import render_settings

        values = {"fake_ip": True, "groups": []}
        with patch("vpn_balancers.route_labels", return_value={}):
            wizard = render_settings(values, ["DIRECT"], wizard=True)
            scenario = render_settings(values, ["DIRECT"], scenario="blocked")

        panel = '<div class="panel dns-table-panel"><form'
        self.assertIn(panel, wizard)
        self.assertIn(panel, scenario)
        self.assertIn('id="dns-table-form" data-dns-wizard', wizard)
        self.assertIn('id="dns-table-form" data-dns-scenario="blocked"', scenario)

    def test_profile_dns_group_labels_show_inheritance_and_explicit_routes(self):
        state = {"name": "Profile", "fallback": "outbound:regional", "revision": "current",
                 "targets": [{"id": "outbound:regional", "label": "Regional <relay>"}],
                 "dns_groups": [{"addresses": [address], "route": route} for address, route in [
                     ("8.8.8.8", "INHERIT"), ("9.9.9.9", "DIRECT"), ("1.1.1.1", "outbound:regional"),
                     ("system", "INHERIT"), ("rcode://name_error", "REJECT"),
                 ]]}
        token = LANGUAGE.set("ru")
        try:
            with patch("vpn_provider_scenario.editor_state", return_value=state):
                groups = dns_panel._profile_dns_groups({"proxy": {"name": "Profile"}})
        finally:
            LANGUAGE.reset(token)

        self.assertEqual([group["display_route"] for group in groups], [
            "По умолчанию · Regional <relay>", "Напрямую (DIRECT)", "Regional <relay>",
            "По умолчанию · REJECT", "REJECT",
        ])

    def test_profile_without_dns_uses_shared_settings_without_old_scenario_override(self):
        old = {"version": 2, "fake_ip": True, "servers": [server("old scenario DNS")]}
        shared = {"version": 2, "fake_ip": False, "servers": [server("shared DNS")]}
        routing = {"main_proxy": "CHANNEL-Plan-VPN", "subscription_scenario": "subscription:Plan VPN",
                   "quick_scenario": "blocked",
                   "scenario_profiles": {"blocked": {"dns": old}}}
        db = {"nodes": [{"proxy": {"name": "Plan VPN"}, "provider_profile": {"dns": {"enable": False}}}]}
        with TemporaryDirectory() as temp:
            path = Path(temp) / "dns-settings.json"
            path.write_text(json.dumps(shared), encoding="utf-8")
            with patch.object(dns_panel, "SETTINGS", path), \
                    patch.object(dns_panel, "ensure_service_dns", side_effect=lambda values: values), \
                    patch("routing_panel.read_settings", return_value=routing), \
                    patch("proxy_manager.read", return_value=db):
                self.assertEqual(dns_panel.persistable(dns_panel.read_settings()), shared)
                routing["main_proxy"] = "LOADBALANCE"
                self.assertEqual(dns_panel.persistable(dns_panel.read_settings()), old)
