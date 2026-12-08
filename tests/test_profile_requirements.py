import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import profile_requirements


def profile(name, *, balance=False, stale=False):
    return {"proxy": {"name": name}, "provider_profile": {"rules": []},
            "balance": balance, "stale": stale, "subscription": "sub"}


class ProfileRequirementsTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(TemporaryDirectory()))
        self.enterContext(patch.object(profile_requirements, "ROOT", self.root))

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


if __name__ == "__main__":
    unittest.main()
