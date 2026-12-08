import json
from pathlib import Path
import sys
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import dns_forwarder
import dns_panel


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
