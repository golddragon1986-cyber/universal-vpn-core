"""Verify the whitelist preset's routing and independent VPN bootstrap DNS."""

import importlib.util
import json
import re
import sys
import tempfile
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
        first = {"id": "first", "name": "blocked-from-ru", "target": "SELECTOR", "quick_scenario": "blocked"}
        outside = {"id": "outside", "name": "geoip-ru", "target": "TRANSIT", "quick_scenario": "outside-ru"}
        last = {"id": "last", "name": "telegram-ip", "target": "SELECTOR"}
        extra = {"id": "extra", "name": "Manual", "target": "SELECTOR"}
        items = [first, outside, last, extra]
        settings = {"quick_scenario": "blocked", "main_proxy": "LOADBALANCE", "services_enabled": True}
        with patch.object(routing_panel, "read_settings", return_value=settings), \
                patch.object(service_routes_panel, "read_services", return_value=items), \
                patch.object(service_routes_panel, "apply_services") as apply, \
                patch("geodata_panel.entries", return_value={}), \
                patch("vpn_balancers.labels", return_value={}):
            page = service_routes_panel.render_services({}, ["SELECTOR"])
            self.assertEqual(re.findall(r'data-rule-id="([^"]+)"', page), ["last", "extra", "first"])
            baseline = json.dumps(["last", "extra", "first"])
            with self.assertRaisesRegex(ValueError, "Общие правила"):
                service_routes_panel.handle_action({"action": ["service_reorder"], "order_before": [baseline],
                                                    "order": [json.dumps(["first", "last", "extra"])]})
            service_routes_panel.handle_action({"action": ["service_reorder"], "order_before": [baseline],
                                                "order": [json.dumps(["extra", "last", "first"])]})
        self.assertEqual(apply.call_args.args[0], [extra, outside, last, first])

    def test_scoped_rules_keep_manual_entries_in_every_scenario(self):
        manual = {"name": "blocked-from-ru", "target": "SELECTOR", "routeros_export": False}
        legacy = {"name": "blocked-from-ru", "target": "SELECTOR", "geo_sets": ["legacy"],
                  "geo_sources": [{"id": "blocked", "category": "*", "whole_file": True, "file_based": True}]}
        outside = {"name": "geoip-ru", "quick_scenario": "outside-ru"}
        whitelist = {"name": "ru-whitelist-domain", "quick_scenario": "whitelist"}
        items = [manual, outside, legacy, whitelist]
        for scenario, expected in (("blocked", [manual, legacy]), ("outside-ru", [manual, outside]),
                                   ("whitelist", [manual, whitelist]), ("all", [manual]), ("custom", [manual])):
            settings = {"quick_scenario": scenario, "outside_ru_geodata": True}
            with self.subTest(scenario=scenario):
                self.assertEqual(quick_scenarios.service_rows(items, settings), expected)

    def test_cached_provider_is_reused_and_same_name_manual_rule_is_kept(self):
        import geodata_panel
        import geodata_service_files

        name, provider = "geoip-ru", "GEO-" + "0" * 32 + "-ip"
        manual = {"name": name, "target": "LOADBALANCE", "networks": ["10.2.3.0/24"]}
        items = [manual.copy()]
        with tempfile.TemporaryDirectory() as folder, \
             patch.object(geodata_panel, "ROOT", Path(folder)), \
             patch.object(geodata_panel, "entries", return_value={"source": {"file": "data.mrs", "behavior": "ipcidr"}}), \
             patch.object(geodata_panel, "handle") as download, \
             patch.object(geodata_service_files, "ROOT", Path(folder)), \
             patch.object(service_routes_panel, "read_services", return_value=items), \
             patch.object(service_routes_panel, "write_services") as save, \
             patch.object(service_routes_panel, "geo_service_rules", return_value=({"geo_count": 11}, [provider])) as compile_rule:
            (Path(folder) / "data.mrs").write_bytes(b"stored source")
            geodata_service_files.provider_file(provider)[0].write_bytes(b"stored provider")
            selected = [(name, "source", "*", "TRANSIT", "ipcidr")]
            quick_scenarios.prepare_geo_rules(selected, Mock(), preset="outside-ru")
            items[1]["name"] = "Renamed preset rule"
            items[1]["enabled"] = False
            quick_scenarios.prepare_geo_rules(selected, Mock(), preset="outside-ru")
        download.assert_not_called()
        compile_rule.assert_called_once()
        save.assert_called_once()
        self.assertEqual(items[0], manual)
        self.assertEqual(len(items), 2)
        self.assertEqual(items[1]["quick_scenario"], "outside-ru")
        self.assertEqual(items[1]["name"], "Renamed preset rule")
        self.assertFalse(items[1]["enabled"])

    def test_fallback_follows_domain_and_network_rules_in_every_scenario(self):
        template = (PACKAGE / "default-config.yaml").read_text(encoding="utf-8")
        template = template.replace("  # END SERVICE-ROUTES", "  - DOMAIN-SUFFIX,manual.test,TRANSIT\n"
                                    "  # END SERVICE-ROUTES\n  # BEGIN NETWORK-PRIORITY\n"
                                    "  - IP-CIDR,10.2.3.0/24,TRANSIT,no-resolve\n  # END NETWORK-PRIORITY")
        for scenario in ("all", "blocked", "outside-ru", "whitelist"):
            with self.subTest(scenario=scenario):
                config = quick_scenarios.compose(template, {"quick_scenario": scenario})
                self.assertLess(config.index("  # END NETWORK-PRIORITY"), config.index(quick_scenarios.RULES[0] + "\n"))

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
                                        geo_inline_rules=Mock(return_value={}), merge_geo_inline=Mock())
        settings = {"main_proxy": "LOADBALANCE", "quick_scenario": "blocked", "services_enabled": False}
        with patch.dict(sys.modules, dns_panel=dns, geodata_panel=geo, service_routes_panel=service), \
                patch.object(dns, "routeros_upstream_dns", return_value=resolver), \
                patch.object(routing_panel, "read_settings", return_value=settings), \
                patch.object(routing_panel, "write_settings") as save:
            quick_scenarios.stage("whitelist", lambda _message: None)
            self.assertEqual(quick_scenarios.service_rows(service.write_services.call_args.args[0]),
                             service.write_services.call_args.args[0])
        self.assertEqual(settings["whitelist_node_dns"], resolver)
        self.assertEqual(settings["quick_scenario"], "whitelist")
        self.assertFalse(settings["services_enabled"])
        save.assert_called_once_with(settings)
        for rule in service.write_services.call_args.args[0]:
            self.assertEqual(rule["target"], "TRANSIT")
            self.assertFalse(rule["routeros_export"])
        downloads = geo.handle.call_args_list
        self.assertEqual(len(downloads), 2)
        for name, call in zip(sources, downloads):
            self.assertEqual(call.args[0]["id"], name)
            self.assertEqual(call.kwargs["vpn_route"], "SELECTOR")
            self.assertEqual(call.kwargs["node_dns"], resolver)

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
        self.assertNotIn("    - MATCH,fake-ip\n", config)
        self.assertIn("  - MATCH,SELECTOR\n  # END QUICK SCENARIO", config)
