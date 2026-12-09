import json
from pathlib import Path
import sys
import unittest
from tempfile import TemporaryDirectory
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import dns_forwarder
import dns_panel
from ui_i18n import LANGUAGE


def server(name, *, zones=None, enabled=True):
    row = {'id': name, 'name': name, 'address': '192.0.2.1', 'route': 'DIRECT', 'enabled': enabled}
    if zones is not None:
        row['zones'] = zones
    return row


class DnsServerZonesTests(unittest.TestCase):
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

    def test_tab_shows_selected_profile_in_standard_dns_table_and_discloses_shared_settings(self):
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
        token = LANGUAGE.set("ru")
        try:
            with patch("routing_panel.read_settings", side_effect=[routing, {**routing, "main_proxy": "DIRECT"}]), \
                    patch("proxy_manager.read", return_value={"nodes": [current]}), \
                    patch("local_dns_zones.render", return_value=""), \
                    patch.object(dns_panel, "route_choices", return_value=["DIRECT"]), \
                    patch.object(dns_panel, "read_settings", return_value=shared):
                result = dns_panel.render()
        finally:
            LANGUAGE.reset(token)

        profile, shared_markup = result.split('<summary>Общие DNS-серверы</summary>', 1)
        self.assertIn("Plan VPN &lt;current&gt;", profile)
        self.assertIn("После применения", profile)
        self.assertIn("tab=vpn&amp;profile_scenario=Plan+VPN&amp;scenario_embed=1&amp;return_tab=dns", profile)
        self.assertEqual(profile.count('<table class="dns-servers-table dns-scope-table">'), 1)
        self.assertIn("<th>Порядок</th><th>Название</th><th>Адрес</th><th>Зоны</th><th>Маршрут</th><th>Состояние</th>", profile)
        self.assertIn("<td>Параллельно</td><td>—</td><td>77.88.8.8</td><td>+.ru</td><td>Напрямую (DIRECT)</td>", profile)
        self.assertIn("<td>Параллельно</td><td>—</td><td>77.88.8.1</td><td>+.ru</td><td>Regional &lt;relay&gt;</td>", profile)
        self.assertIn("<td>—</td><td>—</td><td>77.88.8.2</td><td>+.ru</td><td>Regional &lt;relay&gt;</td><td>Отключено</td>", profile)
        self.assertIn("<td>Параллельно</td><td>—</td><td>https://8.8.8.8/dns-query</td><td>По умолчанию</td><td>Пул профиля</td>", profile)
        self.assertLess(profile.index("+.ru"), profile.index("По умолчанию"))
        self.assertIn("FakeIP отключён для этого профиля.", profile)
        self.assertNotIn("192.0.2.2", profile)
        self.assertIn("192.0.2.2", shared_markup)
        self.assertIn('name="fake_ip" value="1" checked> FakeIP (общая настройка)', shared_markup)

    def test_profile_dns_table_labels_inheritance_and_explicit_routes(self):
        model = {
            "rules": ["MATCH,PROFILE-OUT-1"],
            "proxies": {"Regional <relay>": {"name": "PROFILE-OUT-1"}},
            "dns": {"nameserver": [
                "8.8.8.8#INHERIT", "9.9.9.9#DIRECT", "1.1.1.1#PROFILE-OUT-1",
                "system#INHERIT", "rcode://name_error",
            ]},
        }
        token = LANGUAGE.set("ru")
        try:
            page = dns_panel._profile_dns_table({"provider_profile": model}, model)
        finally:
            LANGUAGE.reset(token)

        self.assertIn("<td>8.8.8.8</td><td>По умолчанию</td><td>По умолчанию · Regional &lt;relay&gt;</td>", page)
        self.assertIn("<td>9.9.9.9</td><td>По умолчанию</td><td>Напрямую (DIRECT)</td>", page)
        self.assertIn("<td>1.1.1.1</td><td>По умолчанию</td><td>Regional &lt;relay&gt;</td>", page)
        self.assertIn("<td>system</td><td>По умолчанию</td><td>По умолчанию · REJECT</td>", page)
        self.assertIn("<td>rcode://name_error</td><td>По умолчанию</td><td>REJECT</td>", page)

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
                self.assertEqual(dns_panel.read_settings(), shared)
                routing["main_proxy"] = "LOADBALANCE"
                self.assertEqual(dns_panel.read_settings(), old)
