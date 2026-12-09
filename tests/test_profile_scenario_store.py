"""Scenario files remain lazy, portable and safe to replace."""

from copy import deepcopy
import base64
import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

import config_backup
import profile_scenario_store as store
import proxy_manager
import vpn_profile_runtime
import vpn_provider_scenario


def profile():
    return {
        "proxy": {"name": "profile"},
        "subscription": "sub",
        "source_label": "Profile",
        "provider_profile": {
            "policy": {"candidate_tags": ["edge"], "fallback_tag": "edge"},
            "proxies": {"edge": {"name": "PROFILE-OUT-1", "type": "direct"}},
            "fallback_target": "PROFILE-OUT-1", "default_target": "PROFILE-OUT-1",
            "rules": ["DOMAIN,example.test,DIRECT", "MATCH,PROFILE-OUT-1"],
            "dns": {"enable": True, "nameserver-policy": {"+.z.test": ["9.9.9.9"], "+.a.test": ["1.1.1.1"]}},
            "ordered_dns_policy": True,
        },
        "provider_scenario": {
            "name": "Edited name", "fallback": "DIRECT",
            "dns": [{"match": "", "address": "1.1.1.1", "enabled": True}],
        },
    }


class ScenarioStoreTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name).resolve()
        self.rules = self.home / "rules"
        self.rules.mkdir()
        for mock in (
            patch.object(store, "ROOT", self.rules),
            patch.object(store, "write", side_effect=lambda path, value: path.write_bytes(value)),
            patch.object(store, "sync_dir"),
            patch.object(config_backup, "ROOT", self.home),
        ):
            mock.start()
            self.addCleanup(mock.stop)

    def test_compacted_index_does_not_open_scenarios_for_summaries_or_connection(self):
        original = profile()
        compact = store.compact({"nodes": [original]}, self.rules)["nodes"][0]
        self.assertNotIn("rules", compact["provider_profile"])
        self.assertNotIn("dns", compact["provider_profile"])
        self.assertEqual(compact["provider_scenario"], {"name": "Edited name", "fallback": "DIRECT"})
        with patch.object(store, "_load", side_effect=AssertionError("unexpected scenario read")):
            self.assertEqual(vpn_provider_scenario.scenario_summary(compact, subscription_name="Sub"),
                             ("Edited name", "DIRECT", "DIRECT"))
            self.assertEqual(vpn_profile_runtime.connection_model(compact)["default_target"], "PROFILE-POOL")
            store.replace_model(compact, deepcopy(original["provider_profile"]))
        model, edits = store.policies(compact)
        self.assertEqual(model, original["provider_profile"])
        self.assertEqual(edits, original["provider_scenario"])
        self.assertEqual(list(model["dns"]["nameserver-policy"]), ["+.z.test", "+.a.test"])
        editor = vpn_provider_scenario.editor_state(compact)
        self.assertEqual(editor["dns"], [{**edits["dns"][0], "address": "1.1.1.1#DIRECT"}])
        self.assertEqual(editor["rules"][0]["match"], "DOMAIN,example.test")

    def test_refresh_keeps_local_edits_and_old_generation_available_until_cleanup(self):
        old = store.compact({"nodes": [profile()]}, self.rules)
        new = deepcopy(old)
        node = new["nodes"][0]
        updated = deepcopy(profile()["provider_profile"])
        updated["rules"][0] = "DOMAIN,updated.test,DIRECT"
        store.replace_model(node, updated)
        new = store.compact(new, self.rules)
        self.assertNotEqual(store.references(old), store.references(new))
        self.assertEqual(store.policies(new["nodes"][0])[1], profile()["provider_scenario"])
        self.assertEqual(store.policies(old["nodes"][0])[0]["rules"][0], "DOMAIN,example.test,DIRECT")
        store.remove_unreferenced(new, self.rules)
        self.assertEqual({p.name for p in (self.rules / store.DIRECTORY).iterdir()}, store.references(new))

    def test_backup_copies_only_referenced_scenarios_and_refuses_missing_files(self):
        original = {"nodes": [profile()], "subscriptions": {"sub": {"provider_profiles": [
            {"name": "Profile", "source_policy": {"rules": [{"domain": ["source.test"]}]}},
        ]}}}
        compact = store.compact(original, self.rules)
        db_path = self.rules / "managed-proxies.json"
        db_path.write_text(json.dumps(compact), encoding="utf-8")
        backup = config_backup.export({"data": {"proxies": {}}})
        names = config_backup.profile_scenario_paths(compact)
        self.assertEqual(len(names), 2)
        self.assertEqual(backup["data"]["proxies"], compact)
        self.assertTrue(names <= backup["config_files"].keys())
        self.assertTrue(names.isdisjoint(config_backup.paths(include_profile_scenarios=False)))
        for name in names:
            content = base64.b64decode(backup["config_files"][name]["base64"])
            self.assertEqual(hashlib.sha256(content).hexdigest(), Path(name).stem)
        path = self.home / sorted(names)[0]
        path.unlink()
        with self.assertRaises(ValueError):
            config_backup.export({"data": {"proxies": compact}})

    def test_saving_the_index_migrates_inline_scenarios_and_leaves_existing_refs_untouched(self):
        path = self.rules / "managed-proxies.json"
        original = {"nodes": [profile()]}
        path.write_text(json.dumps(original), encoding="utf-8")
        with (patch.object(proxy_manager, "DB", str(path)),
              patch.object(proxy_manager, "B", str(self.rules)),
              patch.object(proxy_manager, "durable_replace", side_effect=os.replace)):
            proxy_manager.put(str(path), proxy_manager.read())
            compact = proxy_manager.read()
            refs = store.references(compact)
            self.assertEqual(len(refs), 1)
            with patch.object(store, "_load", side_effect=AssertionError("unexpected scenario read")):
                compact["nodes"][0]["balance"] = True
                proxy_manager.put(str(path), compact)
                self.assertEqual(store.references(proxy_manager.read()), refs)
            self.assertEqual(store.policies(proxy_manager.read()["nodes"][0]),
                             (profile()["provider_profile"], profile()["provider_scenario"]))


if __name__ == "__main__":
    unittest.main()
