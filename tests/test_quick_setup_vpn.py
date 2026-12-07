from html import escape, unescape
import json
import re
import sys
import unittest
from pathlib import Path
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import quick_setup


class QuickSetupVpnTests(unittest.TestCase):
    def test_main_route_default_and_next_steps(self):
        stored = "CHANNEL-existing"
        for choices, expected in (
            (["DIRECT", "LOADBALANCE", stored], "LOADBALANCE"),
            (["DIRECT", stored], stored),
            (["DIRECT"], "DIRECT"),
            ([], ""),
        ):
            with self.subTest(choices=choices), \
                    patch("routing_panel.global_info", return_value={"all": choices, "now": stored}), \
                    patch("routing_panel.read_settings", return_value={"main_proxy": stored}), \
                    patch("proxy_manager.read", return_value={"nodes": []}), \
                    patch("proxy_manager.render", return_value=""), \
                    patch("vpn_subscriptions.render", return_value=""), \
                    patch("vpn_balancers.render", return_value=""):
                page = quick_setup.render()

            form = re.search(r'<form id="quick-main-route"(.*?)</form>', page, re.S)[1]
            self.assertIn(f'data-saved-route="{stored}"', form)
            self.assertRegex(form, rf'<option value="{expected}"[^>]* selected\b')
            self.assertNotIn("<button", form)
            self.assertIn('type="submit" form="quick-main-route" class="quick-next" id="quick-route-next"', page)
            self.assertEqual(re.findall(r'data-step="([^"]+)"', page),
                             ["quick-resources", "quick-vpn", "quick-balance", "quick-rules",
                              "quick-dns", "quick-clients", "quick-apply"])

    def test_vpn_spoilers_use_distinct_bulk_forms_and_share_scripts(self):
        stored = {
            "nodes": [
                {"proxy": {"name": "sub-node", "type": "http"}, "subscription": "sub"},
                {"proxy": {"name": "local-node", "type": "http"}},
            ],
            "subscriptions": {
                "sub": {"name": "Example", "profile": "standard", "engine": "mihomo", "url": "https://example.test/"},
            },
        }
        with patch("routing_panel.global_info", return_value={"now": "DIRECT"}), \
                patch("routing_panel.read_settings", return_value={"main_proxy": "DIRECT"}), \
                patch("proxy_manager.read", return_value=stored), \
                patch("proxy_manager.urllib.request.urlopen", side_effect=OSError), \
                patch("proxy_manager.client_endpoints", return_value={}), \
                patch("vpn_geoip.countries", return_value={}), \
                patch("vpn_clients.binary", return_value=False):
            page = quick_setup.render("connections")

        self.assertEqual(re.findall(r'data-vpn-section="([^"]+)"( open)?>', page),
                         [("subscriptions", ""), ("connections", " open"), ("balancers", "")])
        self.assertNotIn('class="unified-tabs vpn-subnav"', page)
        self.assertIn('data-balancer-open="new"', page)
        self.assertEqual(page.count("function checkAllProxyRows("), 1)
        forms = re.findall(r'<form id="([^"]+)" data-vpn-bulk', page)
        self.assertEqual(len(set(forms)), 2)
        self.assertIn(f'form="{forms[0]}" name="selected" value="sub-node"', page)
        self.assertIn(f'form="{forms[1]}" name="selected" value="local-node"', page)

    def test_subscription_profiles_display_provider_labels_with_one_control_per_vpn_node(self):
        labels = ("First <provider> & primary", "Second <provider> & reserve")
        members = (["planvpn-first", "planvpn-shared"], ["planvpn-shared", "planvpn-second"])
        stored = {
            "nodes": [
                {"proxy": {"name": name, "type": "vless", "server": "vpn.example.test", "port": 443},
                 "subscription": "sub"}
                for name in ("planvpn-first", "planvpn-shared", "planvpn-second")
            ] + [{"proxy": {"name": "local-node", "type": "http"}}],
            "subscriptions": {
                "sub": {
                    "name": "planvpn", "profile": "happ-hwid", "engine": "mihomo", "url": "https://example.test/",
                    "provider_profiles": [
                        {"name": title, "protocol": "VLESS", "transport": "TCP", "security": "REALITY",
                         "format": "JSON", "members": nodes}
                        for title, nodes in zip(labels, members)
                    ],
                },
            },
        }
        with patch("routing_panel.global_info", return_value={"now": "DIRECT"}), \
                patch("routing_panel.read_settings", return_value={"main_proxy": "DIRECT"}), \
                patch("proxy_manager.read", return_value=stored), \
                patch("proxy_manager.urllib.request.urlopen", side_effect=OSError), \
                patch("proxy_manager.client_endpoints", return_value={}), \
                patch("vpn_geoip.countries", return_value={}), \
                patch("vpn_clients.binary", return_value=False):
            page = quick_setup.render("subscriptions")

        subscription, standalone = page.split('data-vpn-section="subscriptions"', 1)[1].split(
            'data-vpn-section="connections"', 1)
        standalone = standalone.split('data-vpn-section="balancers"', 1)[0]
        group = re.search(r'<tbody\b[^>]*\bdata-vpn-group="sub"[^>]*>(.*?)</tbody>', subscription, re.S)[1]
        profiles = re.findall(r'<li class="vpn-profile-row"[^>]*>.*?</li>', group, re.S)
        self.assertEqual(len(profiles), 2)
        for label, nodes in zip(labels, members):
            with self.subTest(label=label):
                row = next((profile for profile in profiles if escape(label) in profile), "")
                self.assertTrue(row, "Provider profile label is missing or not escaped")
                self.assertNotIn(label, subscription)
                self.assertNotIn(escape(label), standalone)
                encoded_members = re.search(r'\bdata-vpn-profile-members="([^"]*)"', row)
                self.assertIsNotNone(encoded_members)
                self.assertEqual(json.loads(unescape(encoded_members[1])), nodes)
                visible = " ".join(unescape(re.sub(r'<[^>]+>', ' ', row)).split())
                self.assertRegex(visible, r'\bVLESS\b\s*.*?\bTCP\b\s*.*?\bREALITY\b\s*.*?\bJSON\b')
        for name in ("planvpn-first", "planvpn-shared", "planvpn-second"):
            self.assertEqual(group.count(f'name="selected" value="{name}"'), 1)
            self.assertEqual(group.count(f'data-node="{name}"'), 1)
            self.assertNotIn(f'data-node="{name}"', standalone)
        self.assertIn('name="selected" value="local-node"', standalone)
        self.assertIn('data-node="local-node"', standalone)
        self.assertNotIn('class="vpn-profile-list"', standalone)
        self.assertNotIn('data-node="local-node"', group)
