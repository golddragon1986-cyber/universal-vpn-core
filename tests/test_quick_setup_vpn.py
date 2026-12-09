from contextlib import contextmanager, nullcontext
from html import escape, unescape
import re
import sys
from tempfile import TemporaryDirectory
import unittest
from pathlib import Path
from unittest.mock import mock_open, patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import quick_setup
import quick_speed
from quick_report import add_capture_to_report, profile_rule_summary, report
from quick_scenarios import stage as stage_scenario
from ui_i18n import text


class QuickSetupVpnTests(unittest.TestCase):
    def test_quick_setup_hosts_the_shared_scenario_dialog_without_sidebar(self):
        from manage_ru_blocked import decorate_page

        page = decorate_page(
            '<html><head></head><body><section id="quick-vpn"></section></body></html>', "quick-setup",
        )

        self.assertIn('<body data-page="quick-setup">', page)
        self.assertIn('<dialog id="scenario-editor"', page)
        self.assertIn('window.reloadPanelView=reloadView;', page)
        self.assertIn('else window.reloadPanelView();', page)
        self.assertIn('if (dnsStep) dnsStep.dispatchEvent(new Event("wizard-dns-open"));', page)
        self.assertNotIn('<div class="panel-shell">', page)

    def test_explicit_speed_checks_pin_only_the_tested_profile_until_the_listener_closes(self):
        profile_route = "CHANNEL-Plan-VPN"
        db = {"nodes": [{"proxy": {"name": "Plan VPN"}, "provider_profile": {"rules": []}}]}
        held = []

        @contextmanager
        def manual_check(names):
            held.extend(names)
            try:
                yield
            finally:
                held.clear()

        @contextmanager
        def listener(route, _scenario, *, node_dns):
            expected = [] if route == "DIRECT" else ["Plan VPN"]
            self.assertEqual(held, expected)
            yield route
            self.assertEqual(held, expected)

        def sample(port, streams, _context):
            self.assertEqual(held, [] if port == "DIRECT" else ["Plan VPN"])
            return {"streams": streams}

        with patch("configuration_draft.preview", return_value=nullcontext()), \
                patch("routing_panel.global_info", return_value={"all": ["DIRECT", profile_route]}), \
                patch("routing_panel.read_settings", return_value={"main_proxy": profile_route}), \
                patch("proxy_manager.read", return_value=db), \
                patch("vpn_profile_runtime.manual_check", side_effect=manual_check) as lease, \
                patch.object(quick_speed, "scenario_config", return_value=({}, ["MATCH," + profile_route])), \
                patch.object(quick_speed, "listener", side_effect=listener), \
                patch.object(quick_speed, "measure_pass", side_effect=sample):
            for route in (profile_route, "scenario", "DIRECT"):
                with self.subTest(route=route):
                    result = quick_speed.measure(route)
                    self.assertEqual(result["route"], route)
                    self.assertEqual(held, [])
            self.assertEqual([call.args for call in lease.call_args_list], [(('Plan VPN',),)] * 2)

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
                    patch("proxy_manager.urllib.request.urlopen", side_effect=OSError), \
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

    def test_subscription_scenario_is_available_for_its_route_in_the_wizard(self):
        routes = ["DIRECT", "CHANNEL-Sweden", "CHANNEL-Riga"]
        profile = {"rules": ["MATCH,proxy"]}
        db = {"nodes": [
            {"proxy": {"name": "Sweden"}, "provider_profile": profile, "source_label": "Sweden & Plan VPN"},
            {"proxy": {"name": "Riga"}, "provider_profile": profile},
            {"proxy": {"name": "Manual"}},
        ]}
        settings = {"main_proxy": "CHANNEL-Sweden", "quick_scenario": "blocked"}
        with patch("routing_panel.global_info", return_value={"all": routes, "now": "DIRECT"}), \
                patch("routing_panel.read_settings", side_effect=lambda *_: dict(settings)), \
                patch("routing_panel.write_settings", side_effect=settings.update), \
                patch("proxy_manager.read", return_value=db), \
                patch("proxy_manager.urllib.request.urlopen", side_effect=OSError), \
                patch("proxy_manager.render", return_value=""), \
                patch("vpn_subscriptions.render", return_value=""), \
                patch("vpn_balancers.render", return_value=""):
            self.assertEqual(quick_setup.confirmed_scenario(), "blocked")
            with self.assertRaises(ValueError):
                stage_scenario("subscription:Riga", lambda _message: None)
            stage_scenario("subscription:Sweden", lambda _message: None)
            page = quick_setup.render()
            self.assertEqual(quick_setup.confirmed_scenario(), "subscription:Sweden")
            with patch.dict(settings, main_proxy="CHANNEL-Riga"):
                self.assertEqual(quick_setup.confirmed_scenario(), "blocked")

        scenario_form = re.search(r'<form id="quick-scenario"(.*?)</form>', page, re.S)[1]
        self.assertIn('data-confirmed-scenario="subscription:Sweden"', scenario_form)
        self.assertIn('<option value="subscription:Sweden" data-profile-route="CHANNEL-Sweden">'
                      'Sweden &amp; Plan VPN</option>', scenario_form)
        self.assertIn('<option value="subscription:Riga" data-profile-route="CHANNEL-Riga" hidden disabled>',
                      scenario_form)
        self.assertNotIn("subscription:Manual", page)
        self.assertIn(f'<option value="custom">{text("Настроить позже")}</option>', scenario_form)
        reserve = re.search(r'<select name="reserve_scenario".*?</select>', page, re.S)[0]
        self.assertNotIn("subscription:", reserve)

    def test_wizard_report_names_the_subscription_scenario_from_the_draft(self):
        settings = {"main_proxy": "CHANNEL-Riga", "quick_scenario": "blocked",
                    "subscription_scenario": "subscription:Riga"}
        db = {"nodes": [{"proxy": {"name": "Riga"}, "provider_profile": {
                            "proxies": {}, "rules": ["GEOIP,ru,DIRECT,no-resolve", "DOMAIN,example.test,proxy", "MATCH,proxy"],
                        }, "provider_scenario": {"name": "Riga & Lab"}}]}
        fake_ip = {"routing-table": "main", "dst-address": "198.18.0.0/16", "gateway": "172.31.41.2"}
        wan_default = {"routing-table": "main", "dst-address": "0.0.0.0/0", "gateway": "192.0.2.254"}
        with patch("configuration_draft.preview", return_value=nullcontext()), \
                patch("configuration_draft.load", return_value={"revision": 8}), \
                patch("route_batch.snapshot", return_value=[]), \
                patch("routing_panel.read_settings", return_value=settings), \
                patch("routing_panel.global_info", return_value={"all": ["CHANNEL-Riga"]}), \
                patch("proxy_manager.read", return_value=db), \
                patch("quick_report.rr.Router") as make_router, \
                patch("quick_report.rr.server_ips", return_value=[]), \
                patch("quick_report.service_destinations", return_value=set()), \
                patch("quick_report.dns_report", return_value={}), \
                patch("vpn_profile_runtime._cached_geo_asset", return_value=(None, None)), \
                patch("service_routes_panel.read_services", return_value=[]):
            router = make_router.return_value
            router.routes.return_value = [wan_default, fake_ip]
            router.addresses.return_value = []
            preview = report("192.0.2.1")

        self.assertEqual(preview["scenario"], "subscription:Riga")
        self.assertEqual(preview["scenario_name"], "Riga & Lab")
        self.assertEqual(preview["scenario_rules"], 2)
        self.assertTrue(preview["geoip_pending"])
        self.assertEqual(preview["routes"], {"planned": 1, "draft": 1, "pending": 1, "added": 1, "removed": 0,
                                            "updated": 0, "capture": True, "warning": False, "blocked": False})

    def test_report_counts_only_the_owned_capture_default(self):
        from client_policy import TABLE, TAG

        owned = {"routing-table": TABLE, "comment": TAG, "dst-address": "0.0.0.0/0", "gateway": "172.31.41.2@main"}
        foreign = {**owned, "comment": "unrelated"}
        client = {"address": "192.0.2.3", "list": "LAN", "enabled": True, "route": "CHANNEL-Riga"}
        for label, active, ports, clients, observed, expected in (
            ("unchanged", True, (), [], [owned, foreign], (True, 0, 0, 0)),
            ("remove", False, (), [], [owned, foreign], (False, 0, 1, 0)),
            ("scoped", False, (("tcp", "443"),), [], [foreign], (True, 1, 0, 0)),
            ("client", False, (), [client], [foreign], (True, 1, 0, 0)),
            ("bypass", False, (), [{**client, "route": "BYPASS"}], [foreign], (False, 0, 0, 0)),
            ("disabled", True, (), [], [{**owned, "disabled": "true"}, foreign], (True, 0, 0, 1)),
        ):
            with self.subTest(case=label), \
                    patch("transit_mode.active", return_value=active), \
                    patch("transit_mode.active_port_matches", return_value=ports):
                plan = dict.fromkeys(("planned", "draft", "added", "removed", "updated", "pending"), 0)
                add_capture_to_report(plan, observed, {"clients": {"rows": clients}})
                self.assertEqual(tuple(plan[key] for key in ("capture", "added", "removed", "updated")), expected)
                self.assertEqual((plan["planned"], plan["draft"], plan["pending"]),
                                 (int(expected[0]), int(expected[0]), sum(expected[1:])))

    def test_profile_geoip_requires_current_provider_cache_for_network_rows(self):
        node = {"provider_profile": {
            "geo_sources": {"GeoIP.dat": {"url": "https://example.test/geoip.dat", "revision": 2}},
            "rules": ["OR,((GEOIP,ru,no-resolve),(IP-CIDR,192.0.2.0/24)),DIRECT", "MATCH,proxy"],
        }}
        with TemporaryDirectory() as folder, patch("vpn_profile_runtime.ROOT", Path(folder)):
            from vpn_profile_runtime import _provider_geo_path

            asset = _provider_geo_path(node["provider_profile"]["geo_sources"]["GeoIP.dat"], "GeoIP.dat")
            asset.parent.mkdir(parents=True)
            self.assertEqual(profile_rule_summary(node), (1, True))
            asset.write_bytes(b"geoip data")
            asset.with_suffix(".revision").write_text("1", encoding="ascii")
            self.assertEqual(profile_rule_summary(node), (1, True))
            asset.with_suffix(".revision").write_text("2", encoding="ascii")
            self.assertEqual(profile_rule_summary(node), (1, False))

        node["provider_profile"]["rules"] = ["SRC-GEOIP,ru,DIRECT", "MATCH,proxy"]
        self.assertEqual(profile_rule_summary(node), (1, False))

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
                patch("proxy_manager.urllib.request.urlopen", mock_open(read_data=(
                    '{"proxies":{"CHANNEL-sub-node":{},"CHANNEL-local-node":{},"SELECTOR":{}}}'
                ))) as request, \
                patch("proxy_manager.client_endpoints", return_value={}) as endpoints, \
                patch("vpn_geoip.countries", return_value={}), \
                patch("vpn_clients.binary", return_value=False):
            page = quick_setup.render("connections")

        request.assert_called_once_with("http://127.0.0.1:9090/proxies", timeout=5)
        endpoints.assert_called_once_with()
        self.assertIn('data-active-count="2"', page)
        self.assertEqual(re.findall(r'data-vpn-section="([^"]+)"( open)?>', page),
                         [("subscriptions", ""), ("connections", " open"), ("balancers", "")])
        self.assertNotIn('class="unified-tabs vpn-subnav"', page)
        self.assertIn('data-balancer-open="new"', page)
        self.assertEqual(page.count("function checkAllProxyRows("), 1)
        self.assertIn("icon.src='/assets/vpn-flags/'", page)
        self.assertNotIn("flagcdn.com", page)
        forms = re.findall(r'<form id="([^"]+)" data-vpn-bulk', page)
        self.assertEqual(len(set(forms)), 2)
        self.assertIn(f'form="{forms[0]}" name="selected" value="sub-node"', page)
        self.assertIn(f'form="{forms[1]}" name="selected" value="local-node"', page)

    def test_subscription_profiles_describe_each_real_connection_once(self):
        labels = ("First <provider> & primary", "Second <provider> & reserve")
        members = (["planvpn-first", "planvpn-shared"], ["planvpn-shared", "planvpn-second"])
        profiles = ("profile-first", "profile-second")
        connections = {
            "planvpn-first": labels[0],
            "planvpn-shared": "Shared <server> & alias",
            "planvpn-second": labels[1],
        }
        stored = {
            "nodes": [
                {"proxy": {"name": name, "type": "vless", "server": "vpn.example.test", "port": 443,
                           "network": "tcp", "tls": True, "reality-opts": {"public-key": "unused"}},
                 "subscription": "sub", "source_label": label}
                for name, label in connections.items()
            ] + [
                {"proxy": {"name": route, "type": "socks5", "server": "127.0.0.1", "port": port},
                 "subscription": "sub", "provider_profile_key": route, "source_label": label,
                 "provider_scenario": {"name": "My profile scenario"} if route == profiles[0] else {}}
                for route, label, port in zip(profiles, labels, (18600, 18601))
            ] + [{"proxy": {"name": "local-node", "type": "http"}}],
            "subscriptions": {
                "sub": {
                    "name": "planvpn", "profile": "happ-hwid", "engine": "mihomo", "url": "https://example.test/",
                    "provider_profiles": [
                        {"name": title, "protocol": "VLESS", "transport": "TCP", "security": "REALITY",
                         "format": "JSON", "members": nodes, "route": route}
                        for title, nodes, route in zip(labels, members, profiles)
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
        rows = re.findall(r'<tr\b[^>]*\bdata-subscription="sub"[^>]*>.*?</tr>', group, re.S)
        self.assertEqual(len(rows), len(connections) + len(profiles))
        self.assertNotIn('class="vpn-profile-list"', group)
        for route in profiles:
            row = next(item for item in rows if f'name="selected" value="{route}"' in item)
            self.assertIn('data-vpn-profile-members=', row)
            self.assertIn('class="vpn-balanced-profile-toggle"', row)
            self.assertIn(f'href="/?tab=vpn&amp;profile_scenario={route}&amp;scenario_embed=1"', row)
            self.assertIn('data-scenario-editor aria-haspopup="dialog"', row)
            if route == profiles[0]:
                self.assertIn('>My profile scenario</a>', row)
            self.assertNotIn('data-vpn-editor=', row)
            self.assertIn(f'data-node="{route}"', row)
            self.assertIn(f'data-vpn-traffic="{route}"', row)
            self.assertIn('name="action" value="proxy_balance"', row)
        for name, label in connections.items():
            with self.subTest(name=name):
                checkbox = f'name="selected" value="{name}"'
                row = next((item for item in rows if checkbox in item), "")
                self.assertEqual(
                    re.findall(r'<td\b[^>]*\bclass="([^"]+)"', row)[-4:],
                    ["vpn-name-cell", "vpn-traffic", "vpn-connection-check", "vpn-connection-state"],
                )
                self.assertIn(escape(label), row)
                self.assertNotIn(label, group)
                self.assertNotIn(escape(label), standalone)
                self.assertEqual(group.count(checkbox), 1)
                self.assertEqual(row.count('name="action" value="proxy_balance"'), 1)
                self.assertIn(f'name="name" value="{name}"', row)
                self.assertEqual(row.count('name="enabled"'), 1)
                self.assertEqual(group.count(f'data-node="{name}"'), 1)
                self.assertRegex(row, rf'<button\b[^>]*\bdata-node="{name}"')
                self.assertIn(f'data-vpn-traffic="{name}"', row)
                self.assertNotIn(f'data-node="{name}"', standalone)
                visible = " ".join(unescape(re.sub(r'<[^>]+>', ' ', row)).split())
                self.assertRegex(visible, r'\bVLESS\b\s*.*?\bTCP\b\s*.*?\bREALITY\b')
                self.assertNotRegex(visible, r'\bJSON\b')
        self.assertIn('name="selected" value="local-node"', standalone)
        self.assertIn('data-node="local-node"', standalone)
        self.assertLess(standalone.index('data-node="local-node"'), standalone.index('data-vpn-traffic="local-node"'))
        self.assertNotIn('class="vpn-profile-list"', standalone)
        self.assertNotIn('data-node="local-node"', group)
