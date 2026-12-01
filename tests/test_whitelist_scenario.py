"""Verify the whitelist preset's routing and independent VPN bootstrap DNS."""

import importlib.util
import json
import re
import sys
import types
import unittest
from pathlib import Path
from unittest.mock import Mock, patch


PACKAGE = Path(__file__).resolve().parents[1] / "vendor" / "panel"
sys.path.insert(0, str(PACKAGE / "panel"))
import quick_scenarios
import quick_setup
import router_routes
import routing_panel
import service_routes_panel

spec = importlib.util.spec_from_file_location("whitelist_dns_test", PACKAGE / "panel" / "dns_panel.py")
dns = importlib.util.module_from_spec(spec)
spec.loader.exec_module(dns)


class WhitelistScenarioTests(unittest.TestCase):
    def test_wizard_only_confirms_a_scenario_saved_by_the_current_installation(self):
        for data, expected in (
            ({}, ""),
            ({"quick_scenario": "custom"}, "custom"),
            ({"quick_scenario": "outside-ru"}, ""),
            ({"quick_scenario": "outside-ru", "outside_ru_geodata": True}, "outside-ru"),
        ):
            with self.subTest(data=data), patch.object(routing_panel, "read_settings", return_value=data):
                self.assertEqual(quick_setup.confirmed_scenario(), expected)

    def test_selected_scenario_limits_table_and_keeps_other_rules_when_reordered(self):
        first = {"id": "first", "name": "blocked-from-ru", "target": "SELECTOR"}
        outside = {"id": "outside", "name": "geoip-ru", "target": "TRANSIT", "quick_scenario": "outside-ru"}
        last = {"id": "last", "name": "telegram-ip", "target": "SELECTOR"}
        items = [first, outside, last]
        settings = {"quick_scenario": "blocked", "main_proxy": "LOADBALANCE", "services_enabled": True}
        with patch.object(routing_panel, "read_settings", return_value=settings), \
                patch.object(service_routes_panel, "read_services", return_value=items), \
                patch.object(service_routes_panel, "apply_services") as apply, \
                patch("geodata_panel.entries", return_value={}), \
                patch("vpn_balancers.labels", return_value={}):
            page = service_routes_panel.render_services({}, ["SELECTOR"])
            self.assertEqual(re.findall(r'data-rule-id="([^"]+)"', page), ["first", "last"])
            self.assertIn('name="order_before" value="[&quot;first&quot;, &quot;last&quot;]"', page)
            service_routes_panel.handle_action({"action": ["service_reorder"],
                                                "order_before": [json.dumps(["first", "last"])],
                                                "order": [json.dumps(["last", "first"])]})
        self.assertEqual(apply.call_args.args[0], [last, outside, first])

    def test_reads_routeros_dns_and_filters_resolver_loops(self):
        router = Mock()
        router.call.return_value = {"servers": "10.0.0.253,8.8.8.8,127.0.0.1",
                                    "dynamic-servers": ["192.168.8.1", "8.8.8.8", "198.18.0.1"],
                                    "use-doh-server": "https://dns.google/dns-query"}
        router.addresses.return_value = [{"address": "10.0.0.253/24"}]
        with patch.object(router_routes, "Router", return_value=router):
            settings = dns.routeros_upstream_dns()
        self.assertEqual(settings, {"bootstrap": ["8.8.8.8", "192.168.8.1"],
                                    "servers": ["https://dns.google/dns-query"]})
        router.call.assert_called_once_with("ip/dns")

    def test_stages_both_whitelist_sources_with_vpn_and_router_dns(self):
        resolver = {"bootstrap": ["9.9.9.9"], "servers": ["9.9.9.9"]}
        sources = {name: {"name": name, "url": url, "behavior": behavior}
                   for name, url, behavior, _ in quick_scenarios.WHITELIST_SOURCES}
        geo = types.SimpleNamespace(TOKEN="test", entries=lambda: sources, handle=Mock())
        service = types.SimpleNamespace(read_services=list, write_services=Mock(),
                                        geo_service_rules=lambda *args, **kwargs: ({}, []),
                                        GEO_INLINE_FIELDS=())
        settings = {"main_proxy": "LOADBALANCE", "quick_scenario": "blocked", "services_enabled": False}
        with patch.dict(sys.modules, dns_panel=dns, geodata_panel=geo, service_routes_panel=service), \
                patch.object(dns, "routeros_upstream_dns", return_value=resolver), \
                patch.object(quick_scenarios, "remove_legacy_ip_rule"), \
                patch.object(routing_panel, "read_settings", return_value=settings), \
                patch.object(routing_panel, "write_settings") as save:
            quick_scenarios.stage("whitelist", lambda _message: None)
            self.assertEqual(quick_scenarios.service_rows(service.write_services.call_args.args[0]),
                             service.write_services.call_args.args[0])
        self.assertEqual(settings["whitelist_node_dns"], resolver)
        self.assertEqual(settings["quick_scenario"], "whitelist")
        self.assertTrue(settings["services_enabled"])
        save.assert_called_once_with(settings)
        for rule in service.write_services.call_args.args[0]:
            self.assertEqual(rule["target"], "TRANSIT")
            self.assertFalse(rule["routeros_export"])
        downloads, route_updates = geo.handle.call_args_list[:2], geo.handle.call_args_list[2:]
        self.assertEqual(len(downloads), 2)
        self.assertEqual(len(route_updates), 2)
        for name, call, update in zip(sources, downloads, route_updates):
            self.assertEqual(call.args[0]["id"], name)
            self.assertEqual(call.kwargs["vpn_route"], "SELECTOR")
            self.assertEqual(call.kwargs["node_dns"], resolver)
            self.assertEqual(update.args[0], {"operation": "set_route", "id": name,
                                              "route": "SELECTOR", "token": geo.TOKEN})

    def test_whitelist_config_keeps_vpn_bootstrap_outside_vpn(self):
        snapshot = {"bootstrap": ["192.168.8.1"], "servers": ["192.168.8.1"]}
        routing = {"main_proxy": "LOADBALANCE", "quick_scenario": "whitelist",
                   "services_enabled": True, "whitelist_node_dns": snapshot}
        values = {"fake_ip": False, "servers": [{"route": "DIRECT", "enabled": True, "address": "8.8.8.8"}]}
        template = (PACKAGE / "default-config.yaml").read_text(encoding="utf-8")
        with patch.object(dns, "read_settings", return_value=values), \
                patch.object(dns, "with_probe_listener", side_effect=lambda value: value), \
                patch.object(routing_panel, "read_settings", return_value=routing), \
                patch("local_dns_zones.configure", side_effect=lambda value: value):
            config = quick_scenarios.compose(dns.apply_settings(template), routing)
        self.assertEqual(dns.list_values(config, "proxy-server-nameserver"), snapshot["servers"])
        self.assertEqual(dns.list_values(config, "direct-nameserver"), snapshot["servers"])
        self.assertTrue(all(server.endswith("#SELECTOR") for server in dns.list_values(config, "nameserver")))
        self.assertIn("    - MATCH,fake-ip\n", config)
        self.assertIn("  - MATCH,SELECTOR\n  # END QUICK SCENARIO", config)
