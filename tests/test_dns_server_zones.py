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

    def test_selected_profile_delegates_only_the_direct_resolver_and_can_switch_back(self):
        routing = {"main_proxy": "CHANNEL-Plan-VPN", "quick_scenario": "blocked", "services_enabled": True}
        db = {"nodes": [{"proxy": {"name": "Plan VPN", "port": 18600},
                         "provider_profile": {"dns": {"enable": True}}}]}
        values = {"fake_ip": False, "servers": [server("shared", zones=["example.test"]), server("default")]}
        base = (Path(dns_panel.__file__).resolve().parents[1] / "default-config.yaml").read_text(encoding="utf-8")
        base = base.replace("  nameserver-policy:\n", '  nameserver-policy:\n    "+.local.test": "tcp://127.0.0.1:1054"\n', 1)
        base = base.replace("  enhanced-mode: fake-ip\n", "  enhanced-mode: fake-ip\n  use-hosts: true\n"
                            "  direct-nameserver: [192.0.2.2]\n  direct-nameserver-follow-policy: false\n", 1)

        with patch("routing_panel.read_settings", return_value=routing), \
                patch("proxy_manager.read", return_value=db), \
                patch("transit_mode.capture_mode", return_value="main"), \
                patch("transit_mode.sniffer_active", return_value=False), \
                patch("service_routes_panel.read_services", return_value=[]), \
                patch("local_dns_zones.configure", side_effect=lambda text: text), \
                patch.object(dns_panel, "read_settings", return_value=values), \
                patch.object(dns_panel, "with_probe_listener", side_effect=lambda text: text), \
                patch.object(dns_panel, "SETTINGS", Path(__file__)):
            delegated = dns_panel.apply_settings(base)
            self.assertEqual(dns_panel.list_values(delegated, "direct-nameserver"), ["udp://127.0.0.1:11400"])
            self.assertEqual(dns_panel.list_values(delegated, "nameserver"), ["tcp://127.0.0.1:1054"])
            self.assertEqual(dns_panel.list_values(delegated, "proxy-server-nameserver"), ["192.0.2.1"])
            self.assertEqual(delegated.count("\n  direct-nameserver-follow-policy:"), 1)
            self.assertIn("  direct-nameserver-follow-policy: true\n", delegated)
            self.assertIn("  use-hosts: true\n", delegated)
            self.assertIn('"+.local.test": "tcp://127.0.0.1:1054"', delegated)
            self.assertIn('"+.example.test": "tcp://127.0.0.1:1054"', delegated)
            self.assertEqual(dns_panel.apply_settings(delegated), delegated)

            routing["main_proxy"] = "LOADBALANCE"
            restored = dns_panel.apply_settings(delegated)
            self.assertEqual(dns_panel.list_values(restored, "direct-nameserver"), ["tcp://127.0.0.1:1054"])
            self.assertIn("  direct-nameserver-follow-policy: false\n", restored)
            self.assertNotIn("udp://127.0.0.1:11400", restored)

    def test_profile_direct_dns_works_before_saving_main_dns_settings(self):
        route = {"main_proxy": "CHANNEL-Plan-VPN", "quick_scenario": "blocked", "services_enabled": True}
        profile = {"proxy": {"name": "Plan VPN", "port": 18601}, "provider_profile": {"dns": {"enable": True}}}
        base = (Path(dns_panel.__file__).resolve().parents[1] / "default-config.yaml").read_text(encoding="utf-8")
        with patch("routing_panel.read_settings", return_value=route), \
                patch("proxy_manager.read", return_value={"nodes": [profile]}), \
                patch("transit_mode.capture_mode", return_value="main"), \
                patch("transit_mode.sniffer_active", return_value=False), \
                patch.object(dns_panel, "with_probe_listener", side_effect=lambda text: text), \
                patch.object(dns_panel, "SETTINGS", Path(__file__).with_suffix(".unsaved")):
            applied = dns_panel.apply_settings(base)
            profile["provider_profile"]["dns"]["enable"] = False
            without_dns = dns_panel.apply_settings(applied)

        self.assertEqual(dns_panel.list_values(applied, "direct-nameserver"), ["udp://127.0.0.1:11401"])
        self.assertEqual(dns_panel.list_values(applied, "nameserver"), dns_panel.list_values(base, "nameserver"))
        self.assertEqual(dns_panel.list_values(without_dns, "direct-nameserver"), dns_panel.list_values(base, "direct-nameserver"))
        self.assertNotIn("direct-nameserver-follow-policy: true", without_dns)

    def test_tab_distinguishes_running_and_draft_profile_dns_from_shared_fakeip(self):
        running = {"main_proxy": "CHANNEL-Active-profile", "quick_scenario": "blocked"}
        drafted = {**running, "main_proxy": "CHANNEL-New-profile"}
        current = {"proxy": {"name": "Active & profile"}, "source_label": "Plan VPN <current>",
                   "provider_profile": {"dns": {"enable": True, "nameserver": ["https://8.8.8.8/dns-query#PROFILE-POOL"],
                                                "nameserver-policy": {"+.ru": ["77.88.8.8", "77.88.8.1#PROFILE-OUT-1"]}},
                                        "proxies": {"Regional <relay>": {"name": "PROFILE-OUT-1"}}}}
        preview = {"proxy": {"name": "New profile"}, "source_label": "Other profile",
                   "provider_profile": {"dns": {"enable": True, "nameserver": ["9.9.9.9"]}}}
        incoming = {"fake_ip": True, "servers": [
            {**server("default"), "address": "192.0.2.20"},
            server("First <local>", zones=["example.test", "other.test"]),
            {**server("Backup", zones=["example.test"]), "address": "192.0.2.22", "route": "BAL-regional"},
            {**server("disabled", enabled=False), "address": "192.0.2.77"},
        ]}
        changed = {"fake_ip": True, "servers": [{**server("draft"), "address": "192.0.2.2"}]}
        db = {"nodes": [current, preview], "balancers": {"BAL-regional": {"name": "Region & test"}}}
        token = LANGUAGE.set("ru")
        try:
            with patch("routing_panel.read_settings", side_effect=[drafted, running]), \
                    patch("proxy_manager.read", return_value=db), \
                    patch("local_dns_zones.render", return_value=""), \
                    patch.object(dns_panel, "route_choices", return_value=["DIRECT"]), \
                    patch.object(dns_panel, "SETTINGS", Path(__file__)), \
                    patch.object(dns_panel, "read_settings", side_effect=[incoming, changed, changed]):
                result = dns_panel.render()
        finally:
            LANGUAGE.reset(token)

        active, planned = result.split("<h3>После применения</h3>", 1)
        self.assertIn("Действует сейчас", active)
        self.assertIn("Plan VPN &lt;current&gt;", active)
        self.assertIn("tab=vpn&amp;profile_scenario=Active+%26+profile&amp;scenario_embed=1&amp;return_tab=dns", active)
        client, profile = active.split("<h4>DNS прямого выхода</h4>", 1)
        self.assertEqual(active.count('<table class="dns-servers-table dns-scope-table">'), 2)
        self.assertIn("<th>Порядок</th><th>Название</th><th>Адрес</th><th>Зоны</th><th>Маршрут</th>", client)
        self.assertIn("<td>1</td><td>First &lt;local&gt;</td><td>192.0.2.1</td><td>example.test</td>", client)
        self.assertIn("<td>2</td><td>Backup</td><td>192.0.2.22</td><td>example.test</td><td>⇄ Region &amp; test</td>", client)
        self.assertIn("<td>1</td><td>First &lt;local&gt;</td><td>192.0.2.1</td><td>other.test</td>", client)
        self.assertIn("<td>1</td><td>default</td><td>192.0.2.20</td><td>По умолчанию</td>", client)
        self.assertIn("DNS по умолчанию используются только без совпадения зоны.", client)
        self.assertLess(client.index("other.test"), client.index("По умолчанию"))
        self.assertIn("<td>Параллельно</td><td>—</td><td>77.88.8.8</td><td>+.ru</td><td>Напрямую (DIRECT)</td>", profile)
        self.assertIn("<td>Параллельно</td><td>—</td><td>77.88.8.1</td><td>+.ru</td><td>Regional &lt;relay&gt;</td>", profile)
        self.assertIn("<td>Параллельно</td><td>—</td><td>https://8.8.8.8/dns-query</td><td>По умолчанию</td><td>Пул профиля</td>", profile)
        self.assertIn("Серверы выбранного списка опрашиваются параллельно.", profile)
        self.assertLess(profile.index("+.ru"), profile.index("По умолчанию"))
        self.assertNotIn("192.0.2.77", active)
        self.assertNotIn("9.9.9.9", active)
        self.assertIn("Other profile", planned)
        self.assertIn("9.9.9.9", planned)
        self.assertIn("192.0.2.2", planned)
        self.assertIn('name="fake_ip" value="1" checked> FakeIP (общая настройка)', planned)
        self.assertIn("FakeIP отключён для этого профиля.", active)

    def test_active_dns_without_saved_table_uses_real_incoming_nameservers(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "rules").mkdir()
            config = "dns:\n  default-nameserver:\n    - 192.0.2.99\n  nameserver:\n    - {}\n"
            (root / "default_config.yaml").write_text(config.format("192.0.2.10"), encoding="utf-8")
            (root / "rules/panel-managed-template.yaml").write_text(config.format("192.0.2.20"), encoding="utf-8")
            with patch.object(dns_panel, "ROOT", root), \
                    patch.object(dns_panel, "SETTINGS", root / "rules/dns-settings.json"):
                self.assertEqual(dns_panel._client_dns_groups({}), [("", False, [{"address": "192.0.2.10", "route": "DIRECT"}])])
                self.assertEqual(dns_panel._client_dns_groups({}, drafted=True),
                                 [("", False, [{"address": "192.0.2.20", "route": "DIRECT"}])])

    def test_whitelist_dns_keeps_forwarder_order_for_zones_and_native_defaults(self):
        zone = server("zone", zones=["example.test"])
        with patch("quick_scenarios.profile", return_value={}), \
                patch("quick_scenarios.scenario_kind", return_value="whitelist"), \
                patch.object(dns_panel, "read_settings", return_value={"servers": [server("default"), zone]}):
            groups = dns_panel._client_dns_groups({})

        self.assertEqual(groups[0], ("example.test", True, [zone]))
        self.assertEqual(groups[1], ("", False, [{"address": value.split("#")[0], "route": "SELECTOR"}
                                                 for value in dns_panel.WHITELIST_CLIENT_DNS]))
