import copy
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from urllib.parse import parse_qs, urlencode


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import service_routes_panel as rules
import configuration_draft
import geodata_service_files
import quick_scenarios


class RuleGeoFilesTests(unittest.TestCase):
    def setUp(self):
        self.saved = []
        self.sources = {"one": {"name": "First", "file": "first.mrs"},
                        "two": {"name": "Second", "file": "second.mrs"}}
        self.trace = []

        def compile_source(sid, category, *, file_based, report):
            self.trace.append((sid, category))
            return {"geo_count": 2}, [f"file-{sid}"]

        def save(items, original, message):
            self.saved[:] = copy.deepcopy(items)
            return "Saved"

        self.enterContext(patch.object(rules, "read_services", side_effect=lambda: copy.deepcopy(self.saved)))
        self.enterContext(patch.object(rules, "apply_services", side_effect=save))
        self.enterContext(patch.object(rules, "geo_service_rules", side_effect=compile_source))
        self.enterContext(patch.object(rules, "route_targets", return_value=["SELECTOR"]))
        self.enterContext(patch("routing_panel.read_settings", return_value={"main_proxy": "LOADBALANCE"}))
        self.enterContext(patch("service_network_policy.rule_network_count", return_value=0))
        self.enterContext(patch("geodata_panel.entries", return_value=self.sources))
        self.remove = self.enterContext(patch("geodata_service_files.remove_providers"))

    def save_rule(self, index=-1, *, files=None, entries="", categories=None):
        data = {"action": ["service_save"], "name": ["Sample"], "target": ["SELECTOR"],
                "index": [str(index)], "domains": [entries], "geo_files_present": ["1"]}
        if files is not None:
            data["geo_file"] = files
        if categories is not None:
            data["geo_categories_present"] = ["1"]
            data["geo_category_ref"] = [json.dumps(pair) for pair in categories]
        return rules.handle_action(data)

    def test_saves_manual_entries_and_two_files_in_one_rule(self):
        self.save_rule(files=["one", "two", "one"], entries="example.test")
        entry, = self.saved
        self.assertEqual(entry["domains"], ["example.test"])
        self.assertEqual([row["id"] for row in entry["geo_sources"]], ["one", "two"])
        self.assertEqual(entry["geo_sets"], ["file-one", "file-two"])
        self.assertEqual(entry["geo_count"], 4)
        self.assertEqual(self.trace, [("one", "*"), ("two", "*")])

    def test_unchecking_a_file_keeps_manual_entries_and_unrelated_category(self):
        self.save_rule(files=["one", "two"], entries="example.test")
        entry = self.saved[0]
        entry["geo_sources"].append({"id": "meta:geosite", "category": "video", "file_based": True})
        entry["geo_sets"].append("original-video")
        self.trace.clear()
        self.save_rule(0, files=["two"], entries="example.test")
        self.assertEqual(self.trace, [("two", "*"), ("meta:geosite", "video")])
        entry, = self.saved
        self.assertEqual(entry["domains"], ["example.test"])
        self.assertEqual([row["id"] for row in entry["geo_sources"]], ["two", "meta:geosite"])
        self.remove.assert_called_with(["file-one", "file-two", "original-video"])

    def test_unchanged_files_are_reused_and_empty_rule_is_rejected(self):
        self.save_rule(files=["one", "two"])
        baseline = copy.deepcopy(self.saved)
        self.trace.clear()
        self.save_rule(0, files=["one", "two"])
        self.assertEqual(self.trace, [])
        self.assertEqual(self.saved, baseline)
        with self.assertRaisesRegex(ValueError, "категорию GeoDAT"):
            self.save_rule(0)
        self.assertEqual(self.saved, baseline)

    def test_failing_second_file_cleans_compiled_files_without_saving(self):
        with self.assertRaisesRegex(ValueError, "больше не найден"):
            self.save_rule(files=["one", "removed"])
        self.remove.assert_called_with(["file-one"])
        self.assertEqual(self.saved, [])

    def test_saves_categories_with_files_and_keeps_geoip_separate_from_geosite(self):
        chosen = [("meta:geosite", "telegram"), ("meta:geoip", "telegram")]
        self.save_rule(files=["one"], entries="example.test", categories=chosen + chosen)
        entry, = self.saved
        self.assertEqual(entry["domains"], ["example.test"])
        self.assertEqual([(ref["id"], ref["category"]) for ref in entry["geo_sources"]],
                         [("one", "*"), *chosen])
        self.assertEqual(self.trace, [("one", "*"), *chosen])
        self.trace.clear()
        self.save_rule(0, files=["one"], entries="example.test", categories=chosen)
        self.assertEqual(self.trace, [])
        self.save_rule(0, files=["one"], entries="example.test", categories=chosen[:1])
        self.assertEqual([(ref["id"], ref["category"]) for ref in self.saved[0]["geo_sources"]],
                         [("one", "*"), chosen[0]])

    def test_invalid_category_cleans_earlier_providers_without_saving(self):
        with self.assertRaisesRegex(ValueError, "Выберите категорию"):
            self.save_rule(files=["one"], categories=[("two", "invalid")])
        self.remove.assert_called_with(["file-one"])
        self.assertEqual(self.saved, [])


class RuleGeoDraftTests(unittest.TestCase):
    def test_discard_removes_new_providers_and_keeps_active_files(self):
        if os.name == "nt":
            self.enterContext(patch("durable_io.os.fchmod", create=True))
            self.enterContext(patch("durable_io.os.fsync"))
            self.enterContext(patch("durable_io.sync_dir"))
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            store = root / "rules"
            store.mkdir()
            state = store / "service-routes.json"
            providers = store / "geodata-services"
            providers.mkdir()
            old_provider = "GEO-" + "0"*32 + "-domain"
            new_provider = "GEO-" + "1"*32 + "-domain"
            old_file = providers / (old_provider + ".mrs")
            new_file = providers / (new_provider + ".mrs")
            old_file.write_bytes(b"applied")
            config = [{"id": "test", "name": "Sample", "target": "SELECTOR",
                       "geo_sets": [old_provider], "geo_count": 1,
                       "geo_sources": [{"id": "old", "category": "*"}]}]
            state.write_text(json.dumps(config), encoding="utf-8")

            def compile_source(*args, **kwargs):
                new_file.write_bytes(b"candidate")
                return {"geo_count": 2}, [new_provider]

            form = urlencode({"action": "service_save", "service_id": "test", "name": "Sample",
                              "geo_files_present": "1", "geo_file": "new"})
            with patch.object(configuration_draft, "ROOT", root), \
                    patch.object(geodata_service_files, "ROOT", providers), \
                    patch.multiple(rules, DATA=str(state), BASE=str(store)), \
                    patch.object(rules, "geo_service_rules", side_effect=compile_source), \
                    patch.object(rules, "route_targets", return_value=["SELECTOR"]), \
                    patch("geodata_panel.entries", return_value={"new": {"file": "source.mrs"}}), \
                    patch("routing_panel.read_settings", return_value={"main_proxy": "LOADBALANCE"}):
                outcome = configuration_draft.stage(form, lambda job: rules.handle_action(parse_qs(job["body"])))
                self.assertTrue(outcome["pending"])
                with configuration_draft.preview():
                    self.assertEqual(rules.read_services()[0]["geo_sets"], [new_provider])
                self.assertEqual(json.loads(state.read_bytes()), config)
                self.assertTrue(new_file.is_file())
                self.assertFalse(configuration_draft.discard()["pending"])
                self.assertFalse(new_file.exists())
                self.assertEqual(old_file.read_bytes(), b"applied")

    def test_scenario_reuses_cached_rule_with_an_extra_selected_file(self):
        stored = [{"name": "geoip-ru", "quick_scenario": "outside-ru",
                   "geo_sources": [
                       {"id": "ru", "category": "*", "file_based": True, "whole_file": True,
                        "source_file": "ru.mrs"},
                       {"id": "custom", "category": "*", "file_based": True, "whole_file": True,
                        "user_selected": True},
                   ], "geo_sets": ["GEO-" + "0"*32 + "-ip", "GEO-" + "1"*32 + "-domain"]}]
        with patch.object(rules, "read_services", return_value=stored), \
                patch.object(rules, "geo_service_rules") as compile_source, \
                patch("geodata_panel.entries", return_value={"ru": {"behavior": "ipcidr", "file": "ru.mrs"}}), \
                patch.object(quick_scenarios, "usable_file", return_value=True):
            quick_scenarios.prepare_geo_rules(
                [("geoip-ru", "ru", "*", "TRANSIT", "ipcidr")], lambda message: None, preset="outside-ru"
            )
        compile_source.assert_not_called()
        self.assertEqual(len(stored[0]["geo_sources"]), 2)
