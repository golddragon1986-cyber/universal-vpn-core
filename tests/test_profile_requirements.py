import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import configuration_draft
import profile_requirements
import proxy_manager
import routing_panel
import vpn_subscriptions


def profile(name, *, balance=False, stale=False):
    return {"proxy": {"name": name}, "provider_profile": {"rules": []},
            "balance": balance, "stale": stale, "subscription": "sub"}


class ProfileRequirementsTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(TemporaryDirectory()))
        self.enterContext(patch.object(profile_requirements, "ROOT", self.root))
        self.enterContext(patch.object(proxy_manager, "B", str(self.root)))

    def save(self, name, data):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(data), encoding="utf-8")

    def test_matches_balancer_rules_and_stops_disabled_unbound_profiles(self):
        db = {"nodes": [
            profile("Auto", balance=True),
            profile("Riga"),
            profile("Active override"),
            profile("Disabled override", balance=True),
            profile("Old but enabled", balance=True, stale=True),
            profile("Standalone"),
            profile("Retired member", stale=True),
        ], "subscriptions": {"sub": {"balance_paused": True}},
            "balance_overrides": {"Active override": True, "Disabled override": False},
            "balancers": {"BAL-test": {"members": ["sub:sub", "node:Standalone", "node:Retired member"]}}}

        self.assertEqual(profile_requirements.required_profiles(db),
                         {"Auto", "Active override", "Old but enabled", "Standalone"})

    def test_keeps_applied_bindings_and_enabled_failover_routes(self):
        db = {"nodes": [profile(name, stale=(name == "Current main")) for name in (
            "Current main", "Client", "Native rule", "Manual", "Shared DNS", "Scenario DNS",
            "Geo source", "Geo index", "Scenario Geo", "Failover", "Legacy task",
            "Disabled client", "Disabled rule", "Disabled DNS", "Disabled task", "Probe only", "Draft only",
        )]}
        self.save("routing-settings.json", {
            "main_proxy": "CHANNEL-Current-main", "scenario_profiles": {"custom": {
                "dns": {"servers": [{"route": "CHANNEL-Scenario-DNS", "enabled": True}]},
                "geodata": {"sources": {"configured": "CHANNEL-Scenario-Geo"}},
            }},
        })
        self.save("client-settings.json", [{"route": "CHANNEL-Client", "enabled": True},
                                           {"route": "CHANNEL-Disabled-client", "enabled": False}])
        self.save("service-routes.json", [{"target": "Native rule"},
                                          {"target": "Disabled rule", "enabled": False}])
        self.save("route-targets.json", {"8.8.4.0/24": "CHANNEL-Manual"})
        self.save("dns-settings.json", {"servers": [{"route": "CHANNEL-Shared-DNS", "enabled": True},
                                                   {"route": "CHANNEL-Disabled-DNS", "enabled": False}]})
        self.save("geodata/sources.json", {"source": {"route": "CHANNEL-Geo-source"}})
        (self.root / "geodata-search-route").write_text("CHANNEL-Geo-index\n", encoding="utf-8")
        self.save("scheduler-tasks.json", {"version": 1, "tasks": {
            "enabled": {"enabled": True, "steps": [
                {"template": "failover_transition", "inputs": {"route": "CHANNEL-Failover"}},
                {"template": "channel", "inputs": {"channel": "Legacy task"}},
                {"template": "check", "inputs": {"channels": ["Probe only"]}},
            ]},
            "disabled": {"enabled": False, "steps": [
                {"template": "channel", "inputs": {"route": "CHANNEL-Disabled-task"}},
            ]},
        }})
        self.save(".configuration-draft/routing-settings.json", {"main_proxy": "CHANNEL-Draft-only"})

        self.assertEqual(profile_requirements.required_profiles(db), {
            "Current main", "Client", "Native rule", "Manual", "Shared DNS", "Scenario DNS",
            "Geo source", "Geo index", "Scenario Geo", "Failover", "Legacy task",
        })

    def test_reuses_unchanged_files_and_notices_atomic_replacements(self):
        db = {"nodes": [profile("Riga")]}
        self.save("routing-settings.json", {"main_proxy": "CHANNEL-Riga"})
        self.assertEqual(profile_requirements.required_profiles(db), {"Riga"})

        with patch.object(Path, "read_bytes", side_effect=AssertionError("unchanged configuration reread")):
            self.assertEqual(profile_requirements.required_profiles(db), {"Riga"})

        self.save("next-routing.json", {"main_proxy": "LOADBALANCE"})
        (self.root / "next-routing.json").replace(self.root / "routing-settings.json")
        self.assertEqual(profile_requirements.required_profiles(db), set())

    def test_pins_actual_bindings_from_applied_configuration_and_draft(self):
        shadow = ".configuration-draft"
        manifest = {
            "files": {"routing-settings.json": {"file": "data-routing"}},
            "scenario_commit": {"scheduler-tasks.json": "data-scheduler"},
            "routes": {"rows": [{"net": "192.0.2.0/24", "target": "CHANNEL-Draft-Route"}]},
            "clients": {"rows": [{"address": "192.0.2.1", "route": "CHANNEL-Draft-Client"}]},
        }
        self.save(shadow + "/manifest.json", manifest)
        self.save(shadow + "/data-routing", {"scenario_profiles": {"custom": {
            "geodata": {"sources": {"source": "CHANNEL-Draft-Geo"}}
        }}})
        self.save(shadow + "/data-scheduler", {"version": 1, "tasks": {"failover": {
            "enabled": True, "steps": [{"template": "failover_transition", "inputs": {"route": "CHANNEL-Draft-Task"}}],
        }}})
        self.save("geodata/sources.json", {"source": {"name": "CHANNEL-Unrelated", "route": "CHANNEL-Source"}})
        (self.root / "geodata-search-route").write_text("CHANNEL-Index", encoding="utf-8")
        db = {"nodes": [profile(name) for name in (
            "Source", "Index", "Draft Geo", "Draft Route", "Draft Client", "Draft Task", "Unrelated",
        )]}

        self.assertEqual(vpn_subscriptions.pinned_channels([node["proxy"]["name"] for node in db["nodes"]]),
                         {"Source", "Index", "Draft Geo", "Draft Route", "Draft Client", "Draft Task"})
        self.assertEqual(profile_requirements.required_profiles(db), {"Source", "Index"})
        with patch.object(configuration_draft, "load", return_value=manifest):
            references, changes = proxy_manager.route_transfer(["Draft Geo", "Draft Route", "Draft Client", "Draft Task"])
            self.assertEqual(changes, {})
            self.assertEqual(len(references), 4)
            self.assertTrue(all("Черновик" in reference for reference in references))
            with self.assertRaisesRegex(ValueError, "черновик"):
                proxy_manager.route_transfer(["Draft Geo"], "LOADBALANCE")

    def test_geo_downloads_and_enabled_tasks_block_deletion_and_implicit_transfer(self):
        self.save("geodata/sources.json", {"source": {"name": "Правила", "route": "CHANNEL-Riga"}})
        (self.root / "geodata-search-route").write_text("CHANNEL-Riga", encoding="utf-8")
        self.save("scheduler-tasks.json", {"version": 1, "tasks": {
            "enabled": {"name": "Возврат", "enabled": True, "steps": [
                {"template": "failover_transition", "inputs": {"route": "CHANNEL-Riga"}},
                {"template": "subscription_switch", "inputs": {"target_route": "BAL-reserve"}},
                {"template": "check", "inputs": {"channels": ["Probe"], "routes": ["BAL-probe"]},
                 "conditions": [{"reference": {"channel": "Published"}}]},
            ]},
            "disabled": {"name": "Черновой тест", "enabled": False, "steps": [
                {"template": "channel", "inputs": {"channel": "Disabled"}},
            ]},
        }})
        with patch.object(configuration_draft, "load", return_value={}):
            references, changes = proxy_manager.route_transfer(["Riga", "Disabled", "BAL-reserve", "Probe", "Published"])
            self.assertEqual(len(references), 6)
            self.assertEqual(changes, {})
            self.assertFalse(any("Disabled" in reference for reference in references))
            with self.assertRaisesRegex(ValueError, "Источник GeoDAT"):
                proxy_manager.route_transfer(["Riga"], "LOADBALANCE")
            with self.assertRaisesRegex(ValueError, "Возврат"):
                proxy_manager.route_transfer(["BAL-reserve"], "LOADBALANCE")
            with (patch.object(proxy_manager, "read", return_value={"nodes": [profile("Riga")]}),
                  patch.object(proxy_manager, "save") as save):
                with self.assertRaisesRegex(ValueError, "Удаление заблокировано"):
                    proxy_manager.delete_many(["Riga"])
                save.assert_not_called()
        self.assertEqual(profile_requirements.required_profiles({"nodes": [profile("Riga"), profile("Probe")]}),
                         {"Riga"})

    def test_explicit_transfer_keeps_configuration_shapes(self):
        self.save("routing-settings.json", {
            "main_proxy": "CHANNEL-Riga", "scenario_profiles": {"custom": {
                "fallback": "CHANNEL-Riga", "geodata": {"sources": {"source": "CHANNEL-Riga"}},
            }}, "other": "CHANNEL-Riga",
        })
        self.save("route-targets.json", {"192.0.2.0/24": "CHANNEL-Riga"})
        self.save("client-settings.json", [{"route": "CHANNEL-Riga", "enabled": False, "address": "192.0.2.1"}])
        self.save("dns-settings.json", {"version": 2, "servers": [
            {"route": "CHANNEL-Riga", "name": "DNS 1", "enabled": True},
        ]})

        with (patch.object(configuration_draft, "load", return_value={}),
              patch.object(routing_panel, "global_info", return_value={}),
              patch.object(routing_panel, "available_main_routes", return_value=["LOADBALANCE"])):
            references, changes = proxy_manager.route_transfer(["Riga"], "LOADBALANCE")
        self.assertEqual(len(references), 6)
        settings = changes[self.root / "routing-settings.json"]
        self.assertEqual(settings["main_proxy"], "LOADBALANCE")
        self.assertEqual(settings["scenario_profiles"]["custom"]["fallback"], "LOADBALANCE")
        self.assertEqual(settings["scenario_profiles"]["custom"]["geodata"]["sources"]["source"], "LOADBALANCE")
        self.assertEqual(settings["other"], "CHANNEL-Riga")
        self.assertEqual(changes[self.root / "route-targets.json"]["192.0.2.0/24"], "LOADBALANCE")
        self.assertEqual(changes[self.root / "client-settings.json"][0]["route"], "LOADBALANCE")
        self.assertEqual(changes[self.root / "dns-settings.json"]["servers"][0]["route"], "LOADBALANCE")


if __name__ == "__main__":
    unittest.main()
