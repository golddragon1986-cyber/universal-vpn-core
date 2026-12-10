import copy
import importlib.util
import json
import sys
import unittest
from pathlib import Path
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import scenario_manual_json as editor

dns_spec = importlib.util.spec_from_file_location("manual_scenario_dns", PANEL / "dns_panel.py")
dns_panel = importlib.util.module_from_spec(dns_spec)
dns_spec.loader.exec_module(dns_panel)


class ManualScenarioJsonTests(unittest.TestCase):
    def setUp(self):
        self.key = "scenario-1"
        self.settings = {"main_proxy": "CHANNEL-server", "scenario_profiles": {
            self.key: {"name": "Custom", "future_field": {"enabled": True}},
            "scenario-2": {"name": "Other scenario"},
        }}
        self.shared = {"name": "Shared", "target": "DIRECT", "domains": ["shared.example"]}
        self.other = {"id": "other", "name": "Other", "quick_scenario": "scenario-2", "domains": ["other.example"]}
        self.rule = {"id": "first", "name": "First", "quick_scenario": self.key, "scenario_custom": True,
                     "domains": ["old.example"], "extra": ["preserved"]}
        self.items = [self.shared, self.rule, self.other]
        self.catalog = {"dns-geosite": {"file": "stored.dat", "kind": "geodat"}}

    def document(self):
        return editor.document(self.key, self.settings, self.items, self.catalog)

    def save(self, doc):
        with patch.dict(sys.modules, dns_panel=dns_panel), \
                patch("geodata_panel.entries", return_value=self.catalog), \
                patch.object(editor.service, "read_services", return_value=self.items), \
                patch.object(editor.service, "write_services") as rules, \
                patch("routing_panel.write_settings") as settings:
            editor.save(self.key, json.dumps(doc), copy.deepcopy(self.settings))
        return rules, settings

    def test_scoped_json_updates_and_reorders_rules_with_dns(self):
        doc = self.document()
        self.assertIsNone(doc["profile"]["dns"])
        doc["profile"].update(name="Renamed", fallback="REJECT", dns={
            "fake_ip": False,
            "groups": [{"id": "one", "name": "Cloudflare", "mode": "parallel", "addresses": ["1.1.1.1", "1.0.0.1"],
                        "zones": ["example"], "route": "SELECTOR", "enabled": True, "fake_ip": None}],
        })
        doc["profile"]["geodata"]["included"] = ["dns-geosite"]
        doc["rules"][0]["domains"] = ["new.example"]
        doc["rules"].insert(0, {"name": "New", "target": "DIRECT", "port_matches": [{"protocol": "tcp", "ports": "443"}]})
        rules, settings = self.save(doc)
        written = rules.call_args.args[0]
        self.assertEqual([row["name"] for row in written], ["Shared", "New", "Other", "First"])
        self.assertEqual(written[0], self.shared)
        self.assertEqual(written[2], self.other)
        self.assertEqual(written[3]["extra"], ["preserved"])
        self.assertEqual(written[3]["domains"], ["new.example"])
        values = settings.call_args.args[0]["scenario_profiles"][self.key]
        self.assertEqual(values["future_field"], {"enabled": True})
        self.assertEqual(values["geodata"], {"included": ["dns-geosite"]})
        self.assertEqual(values["dns"]["groups"][0]["route"], "SELECTOR")
        self.assertFalse(values["dns"]["fake_ip"])

    def test_stale_and_out_of_scope_edits_are_rejected(self):
        opened = self.document()
        self.rule["name"] = "Already changed"
        with self.assertRaisesRegex(ValueError, editor.STALE.replace(".", r"\.")):
            self.save(opened)
        for invalid in (
                {"id": "other", "name": "Other"},
                {"name": "Unsafe GeoDAT", "geo_sources": [{"id": "dns-geosite", "category": "*",
                                                         "source_file": "/etc/config"}]},
                {"name": "Nonboolean rule", "enabled": 1, "domains": ["example.test"]}):
            with self.subTest(invalid=invalid):
                requested = self.document()
                requested["rules"].append(invalid)
                with self.assertRaises(ValueError):
                    self.save(requested)

    def test_preset_rules_include_deferred_sources_and_record_deletion(self):
        self.key = "outside-ru"
        doc = self.document()
        self.assertEqual(len(doc["rules"]), 2)
        first = doc["rules"].pop(0)
        rules, settings = self.save(doc)
        updated = rules.call_args.args[0]
        self.assertEqual(updated[:3], self.items)
        self.assertTrue(updated[-1]["scenario_deferred"])
        values = settings.call_args.args[0]["scenario_profiles"][self.key]
        self.assertEqual(values["removed_rules"], [first["name"]])

    def test_roundtrip_performs_no_writes(self):
        rules, settings = self.save(self.document())
        rules.assert_not_called()
        settings.assert_not_called()


if __name__ == "__main__":
    unittest.main()
