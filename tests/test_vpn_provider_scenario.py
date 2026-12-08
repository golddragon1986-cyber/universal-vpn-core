from copy import deepcopy
import json
from pathlib import Path
import sys
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

import proxy_manager
import vpn_profile_runtime as runtime
import vpn_provider_scenario as scenario


def profile():
    return {
        "subscription": "sub", "source_label": "Example", "proxy": {"name": "profile-test", "port": 18601},
        "provider_profile": {
            "proxies": {"edge": {"name": "PROFILE-OUT-2"}},
            "rules": ["AND,((DST-PORT,443),(NETWORK,udp)),REJECT", "GEOIP,private,DIRECT,no-resolve",
                      "MATCH,PROFILE-POOL"],
            "bittorrent_positions": [1], "default_target": "DIRECT", "fallback_target": "REJECT",
            "dns": {"enable": True, "ipv6": False, "nameserver": ["https://dns.test/dns-query#PROFILE-OUT-2"]},
        },
    }


class ProviderScenarioTests(unittest.TestCase):
    def test_import_preserves_nested_match_order_and_distinct_default_and_pool_fallback(self):
        node = profile()
        state = scenario.editor_state(node)
        self.assertEqual(state["fallback"], "PROFILE-POOL")
        self.assertEqual([row["match"] for row in state["rules"]], [
            "AND,((DST-PORT,443),(NETWORK,udp))", "PROTOCOL,bittorrent", "GEOIP,private,no-resolve",
        ])
        self.assertEqual(state["dns"][0]["address"], "https://dns.test/dns-query#outbound:edge")
        self.assertEqual(runtime.profile_model(node)["fallback_target"], "REJECT")

    def test_edits_follow_outbound_tags_after_feed_reorders_nodes(self):
        node = profile()
        state = scenario.editor_state(node)
        node["provider_scenario"] = {
            "rules": [{"match": "DOMAIN,example.test", "target": "outbound:edge", "enabled": True},
                      {**state["rules"][2], "enabled": False}],
            "dns": state["dns"],
        }
        node["provider_profile"]["proxies"]["edge"]["name"] = "PROFILE-OUT-3"
        effective = runtime.profile_model(node)
        self.assertEqual(runtime.profile_rules(effective, bittorrent=True),
                         ["DOMAIN,example.test,PROFILE-OUT-3", "MATCH,PROFILE-POOL"])
        self.assertEqual(effective["dns"]["nameserver"], ["https://dns.test/dns-query#PROFILE-OUT-3"])
        self.assertEqual(node["provider_profile"]["rules"][-1], "MATCH,PROFILE-POOL")

    def test_name_save_keeps_imported_rules_live_and_can_be_reset(self):
        initial = {"nodes": [profile()]}
        saved = deepcopy(initial)

        def persist(_path, db):
            saved.update(deepcopy(db))

        with patch.object(proxy_manager, "read", return_value=saved), \
                patch.object(proxy_manager, "put", side_effect=persist), \
                patch.object(proxy_manager, "sync"), patch.object(runtime, "ensure"):
            state = scenario.editor_state(saved["nodes"][0])
            scenario.save("profile-test", json.dumps({**state, "name": "My scenario"}))
            self.assertEqual(saved["nodes"][0]["provider_scenario"], {"name": "My scenario"})
            node = saved["nodes"][0]
            node["provider_profile"]["rules"].insert(0, "DOMAIN,fresh.test,DIRECT")
            state = scenario.editor_state(node)
            self.assertEqual(state["rules"][0]["match"], "DOMAIN,fresh.test")
            scenario.save("profile-test", json.dumps({"revision": state["revision"], "reset": True}))
            self.assertNotIn("provider_scenario", saved["nodes"][0])

    def test_stale_and_unsupported_edits_do_not_apply(self):
        node = profile()
        state = scenario.editor_state(node)
        rows = [{"match": "AND,((NETWORK,tcp),(RULE-SET,external))", "target": "DIRECT", "enabled": True}]
        with patch.object(proxy_manager, "read", return_value={"nodes": [node]}), \
                patch.object(proxy_manager, "put") as put, patch.object(runtime, "ensure") as ensure:
            for payload in ({**state, "revision": "old"}, {**state, "rules": rows}):
                with self.assertRaises(ValueError):
                    scenario.save("profile-test", json.dumps(payload))
            put.assert_not_called()
            ensure.assert_not_called()

    def test_apply_failure_restores_saved_profile(self):
        old = {"nodes": [profile()]}
        state = scenario.editor_state(old["nodes"][0])
        payload = {**state, "fallback": "DIRECT"}
        with patch.object(proxy_manager, "read", return_value=old), \
                patch.object(proxy_manager, "put") as put, patch.object(runtime, "ensure"), \
                patch.object(proxy_manager, "sync", side_effect=[RuntimeError(), None]):
            with self.assertRaisesRegex(ValueError, "Не удалось применить"):
                scenario.save("profile-test", json.dumps(payload))
        self.assertEqual(put.call_args_list[0].args[1]["nodes"][0]["provider_scenario"], {"fallback": "DIRECT"})
        self.assertEqual(put.call_args.args[1], old)
