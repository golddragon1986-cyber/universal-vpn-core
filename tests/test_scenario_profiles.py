import importlib.util
import json
import sys
import tempfile
import unittest
from pathlib import Path
from urllib.parse import parse_qs, urlencode
from unittest.mock import patch


PACKAGE = Path(__file__).resolve().parents[1] / "vendor" / "panel"
sys.path.insert(0, str(PACKAGE / "panel"))
import configuration_draft
import network_priority
import quick_scenarios
import routing_panel
import scenario_panel
import service_routes_panel
from ui_i18n import LANGUAGE

spec = importlib.util.spec_from_file_location("scenario_dns_test", PACKAGE / "panel" / "dns_panel.py")
dns_panel = importlib.util.module_from_spec(spec)
spec.loader.exec_module(dns_panel)


class ScenarioProfilesTests(unittest.TestCase):
    def test_inactive_whitelist_shows_both_transit_rules_before_preparation(self):
        settings = {"quick_scenario": "outside-ru"}
        shared = {"name": "Shared rule", "target": "SELECTOR"}
        token = LANGUAGE.set("ru")
        try:
            page = scenario_panel.render_rules("whitelist", settings, [shared], str, "")
            labels = ("Shared rule", "ru-whitelist-domain", "ru-whitelist-ip", "Маршрут по умолчанию")
            positions = [page.index(label) for label in labels]
            self.assertEqual(positions, sorted(positions))
            self.assertEqual(page.count("<td>TRANSIT</td>"), 2)
            self.assertEqual(page.count("Подготовится при выборе сценария"), 2)
            self.assertEqual(quick_scenarios.service_rows([shared], settings), [shared])

            edited = {"id": "prepared", "name": "Edited domains", "target": "DIRECT", "enabled": False,
                      "quick_scenario": "whitelist", "scenario_rule": "ru-whitelist-domain"}
            page = scenario_panel.render_rules("whitelist", settings, [shared, edited], str, "")
            self.assertIn('owner_scenario=whitelist#service-editor">Edited domains</a>', page)
            self.assertNotIn("ru-whitelist-domain", page)
            self.assertEqual(page.count("Подготовится при выборе сценария"), 1)
            self.assertEqual(page.count("<td>TRANSIT</td>"), 1)
            self.assertIn("<td>DIRECT</td><td>Отключено</td>", page)
        finally:
            LANGUAGE.reset(token)

    def test_editing_an_inactive_scenario_keeps_the_active_configuration(self):
        source = {"blocked": {"name": "blocked-from-ru", "url": "https://example.test/blocked.mrs"}}
        active = {"main_proxy": "LOADBALANCE", "quick_scenario": "all", "services_enabled": True}
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            path = root / "rules" / "routing-settings.json"
            path.parent.mkdir()
            path.write_text(json.dumps(active), encoding="utf-8")
            with patch.object(configuration_draft, "ROOT", root), \
                    patch.object(routing_panel, "BASE", path.parent), \
                    patch.object(routing_panel, "SETTINGS", path), \
                    patch("durable_io.write", side_effect=lambda path, data: Path(path).write_bytes(data)), \
                    patch.dict(sys.modules, dns_panel=dns_panel), \
                    patch("geodata_panel.entries", return_value=source), \
                    patch.object(service_routes_panel, "read_services", return_value=[]), \
                    patch.object(scenario_panel, "fallback_routes", return_value=["SELECTOR", "DIRECT"]):
                def stage(action, fields):
                    def execute(payload):
                        return scenario_panel.save(action, parse_qs(payload["body"]))
                    return configuration_draft.stage(urlencode({"action": action, "scenario": "blocked", **fields}), execute)

                stage("scenario_save", {"name": "Custom name", "fallback": "SELECTOR",
                                        "download_route": "SELECTOR", "download_source_blocked": "DIRECT"})
                stage("scenario_dns_save", {"servers": json.dumps([
                    {"id": "test", "name": "Test", "address": "8.8.8.8", "route": "DIRECT", "enabled": True}
                ])})
                self.assertEqual(routing_panel.read_settings(), active)
                self.assertEqual(json.loads(path.read_bytes()), active)
                with configuration_draft.preview():
                    draft = routing_panel.read_settings()
                    self.assertEqual(draft["quick_scenario"], "all")
                    self.assertEqual(quick_scenarios.profile(draft, "blocked")["fallback"], "SELECTOR")
                    self.assertEqual(quick_scenarios.download_route("blocked", source, "blocked"), "DIRECT")
                    self.assertIsNone(quick_scenarios.download_route("blocked", source))
                    self.assertFalse(quick_scenarios.profile(draft, "blocked")["dns"]["fake_ip"])
                configuration_draft.discard()
                self.assertFalse(configuration_draft.status()["pending"])

    def test_compiler_places_scenario_ipv4_and_domains_after_shared_rules(self):
        shared = {"name": "Shared", "target": "SELECTOR", "networks": ["93.184.216.0/24"]}
        owned = {"name": "Owned", "target": "TRANSIT", "quick_scenario": "outside-ru",
                 "networks": ["93.184.216.1/32"]}
        settings = {"quick_scenario": "outside-ru", "outside_ru_geodata": True,
                    "services_enabled": True, "main_proxy": "LOADBALANCE",
                    "scenario_profiles": {"outside-ru": {"fallback": "DIRECT", "dns": {"fake_ip": False}}}}
        base = (PACKAGE / "default-config.yaml").read_text(encoding="utf-8")
        base = base.replace("  # END SERVICE-ROUTES", "  - DOMAIN-SUFFIX,shared.test,SELECTOR\n"
                            + quick_scenarios.SCENARIO_SERVICE_START
                            + "  - DOMAIN-SUFFIX,owned.test,TRANSIT\n  # END SERVICE-ROUTES")
        with tempfile.TemporaryDirectory() as work, \
                patch.object(network_priority, "ROOT", Path(work)), \
                patch.object(network_priority, "write", side_effect=lambda path, data: path.write_bytes(data)), \
                patch.object(service_routes_panel, "read_services", return_value=[owned, shared]), \
                patch.object(routing_panel, "read_settings", return_value=settings), \
                patch("router_routes.read_targets", return_value={}), \
                patch("vpn_balancers.labels", return_value={}):
            composed = network_priority.apply(base)
            result = quick_scenarios.compose(composed, settings)
        expected = ["DOMAIN-SUFFIX,shared.test", network_priority.RULE_START, "DOMAIN-SUFFIX,owned.test",
                    network_priority.SCENARIO_RULE_START, quick_scenarios.RULES[0] + "\n"]
        offsets = [result.index(marker) for marker in expected]
        self.assertEqual(offsets, sorted(offsets))
        self.assertIn("  - MATCH,DIRECT", result.split(quick_scenarios.RULES[0] + "\n", 1)[1])
        self.assertIn("    - MATCH,real-ip", result)

    def test_explicit_dns_profile_beats_preset_mode_and_leaves_shared_settings(self):
        settings = {"quick_scenario": "whitelist", "services_enabled": True, "main_proxy": "LOADBALANCE",
                    "scenario_profiles": {"whitelist": {"dns": {"version": 2, "fake_ip": False, "servers": [
                        {"id": "one", "name": "Scenario DNS", "address": "1.1.1.1", "route": "DIRECT", "enabled": True}
                    ]}}}}
        with patch.object(routing_panel, "read_settings", return_value=settings):
            self.assertTrue(dns_panel.real_ip_default())
            self.assertEqual(dns_panel.read_settings()["servers"][0]["name"], "Scenario DNS")
