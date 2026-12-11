"""Selecting another leastLoad group must not change the provider's source model."""

from copy import deepcopy
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

import profile_scenario_store as store
import scheduler
from test_vpn_profile_config import profile
from vpn_profile_config import compile_profile
import vpn_profile_runtime as runtime
import vpn_subscriptions as subscriptions


def two_pools():
    source = profile()
    source["routing"]["balancers"].insert(0, {
        "tag": "spare", "selector": ["vpn-extra", "vpn-auto-1"],
        "strategy": {"type": "leastLoad", "settings": {"expected": 1, "maxRTT": "500ms"}},
    })
    source["routing"]["rules"].insert(0, {"inboundTag": ["http-in"], "balancerTag": "spare"})
    return source


class ProfilePoolGroupTests(unittest.TestCase):
    def test_scoped_group_is_the_default_and_alternatives_keep_their_own_fallback(self):
        source = two_pools()
        original = deepcopy(source)
        default = compile_profile(profile())
        self.assertNotIn("pool_groups", default)
        model = compile_profile(source)
        self.assertEqual(source, original)
        self.assertEqual({k: v for k, v in model.items() if k != "pool_groups"}, default)
        self.assertEqual(list(model["pool_groups"]), ["spare"])
        spare = model["pool_groups"]["spare"]
        self.assertEqual(spare["policy"]["candidate_tags"], ["vpn-extra", "vpn-auto-1"])
        self.assertEqual(spare["policy"]["max_rtt_ms"], 500)
        self.assertEqual(spare["fallback_target"], "REJECT")
        for tag, target in (("block", "REJECT"), ("direct", "DIRECT"), ("vpn-auto-1", "PROFILE-OUT-2")):
            source["routing"]["balancers"][0]["fallbackTag"] = tag
            self.assertEqual(compile_profile(source)["pool_groups"]["spare"]["fallback_target"], target)
        source["routing"]["rules"][0]["inboundTag"] = ["socks-in"]
        with self.assertRaises(ValueError):
            compile_profile(source)

    def test_invalid_or_non_vpn_groups_are_skipped_individually(self):
        source = two_pools()
        source["outbounds"].append({"tag": "internal-dns", "protocol": "dns"})
        expected = compile_profile(source)
        spare = source["routing"]["balancers"][0]
        source["routing"]["balancers"].extend([
            None, {"tag": "empty", "strategy": None}, {**spare, "tag": ["invalid"]},
            {**spare, "tag": "bad", "strategy": {"type": "leastLoad", "settings": {"maxRTT": -5}}},
            {**spare, "tag": "single", "selector": ["vpn-extra"]},
            {**spare, "tag": "bypass", "selector": ["vpn-", "direct"]},
            {**spare, "tag": "blocked", "selector": ["vpn-", "block"]},
            {**spare, "tag": "unsupported", "fallbackTag": "internal-dns"},
            {**spare, "tag": "unknown", "fallbackTag": "foreign"},
            {**spare, "tag": "duplicate"}, {**spare, "tag": "duplicate"},
        ])
        self.assertEqual(compile_profile(source), expected)
        source["routing"]["balancers"].pop(0)
        self.assertNotIn("pool_groups", compile_profile(source))

    def test_compact_full_and_connection_models_use_the_same_group_and_flow(self):
        source = compile_profile(two_pools())
        original = deepcopy(source)
        flow = scheduler.default_profile_flow()
        flow[0].update(next="", conditions=[{"output": "successful_count", "op": "gt", "value": 0, "next": "rank"}])
        settings = {"group": "spare", "values": {"max_rtt_ms": 190}, "flow": flow}
        node = {"provider_profile": source, "provider_pool_settings": settings,
                "provider_scenario": {"fake_ip": False}, "proxy": {"name": "local"}}
        with TemporaryDirectory() as directory, patch.object(store, "ROOT", Path(directory)), \
                patch.object(store, "write", Path.write_bytes):
            compact = store.compact({"nodes": [node]}, directory)["nodes"][0]
            self.assertEqual(compact["provider_profile"]["pool_groups"], original["pool_groups"])
            full = runtime.profile_model(compact)
            self.assertEqual(full["rules"], original["rules"])
            self.assertFalse(full["fake_ip"])
            task = runtime._selection_task("local", full["policy"], full["policy"]["candidate_tags"], 3)
            probe = scheduler.validate(task, profile_pool=True)["steps"][0]
            self.assertEqual(probe["inputs"]["group"], "spare")
            self.assertEqual(probe["conditions"], flow[0]["conditions"])
            for build in (runtime.profile_model, runtime.connection_model):
                selected = build(compact)
                self.assertEqual(selected["policy"]["balancer_tag"], "spare")
                self.assertEqual(selected["policy"]["max_rtt_ms"], 190)
                self.assertEqual(selected["policy"]["task_flow"], flow)
                self.assertEqual(runtime._pool(selected, ())["proxies"][0]["type"], "reject")
                stale = build({**compact, "provider_pool_settings": {**settings, "group": "gone"}})
                self.assertEqual(stale["policy"], original["policy"])
                self.assertEqual(stale["fallback_target"], "DIRECT")
                native = build({**compact, "provider_balance_strategy": "round-robin"})
                self.assertEqual(native["policy"], original["policy"])
                self.assertEqual(native["balance_strategy"], "round-robin")
        self.assertEqual(source, original)

    def test_subscription_members_follow_selection_strategy_and_feed_changes(self):
        source = two_pools()
        sub = {"name": "Plan"}
        nodes = []
        db = {"subscriptions": {"sid": sub}, "nodes": nodes}

        def refresh():
            groups = []
            physical = subscriptions.parse_response(json.dumps([source]), "mihomo", profile_groups=groups)
            if not nodes:
                nodes.extend({"proxy": {"name": item["server"]}, "subscription": "sid",
                              "source_key": subscriptions.identity(item)} for item in physical)
                nodes.append({**nodes[0], "proxy": {"name": "other"}, "subscription": "another"})
                nodes.append({**nodes[0], "proxy": {"name": "stale"}, "stale": True})
            subscriptions._update_provider_routes([(groups[0], compile_profile(source))], "sid", sub, nodes,
                                                  set(), lambda name, *_: {"name": name, "type": "socks5"})
            subscriptions._update_provider_profiles(sub, groups, nodes, "sid")
            return sub["provider_profiles"][0]["members"]

        self.assertEqual(refresh(), ["first.example", "second.example"])
        node = nodes[-1]
        node["provider_pool_settings"] = {"group": "spare", "values": {}}
        subscriptions.sync_profile_members(db, node)
        self.assertEqual(sub["provider_profiles"][0]["members"], ["extra.example", "first.example"])
        self.assertEqual(node["provider_profile_member_keys"], [n["source_key"] for n in nodes[:2]])
        node["provider_balance_strategy"] = "round-robin"
        subscriptions.sync_profile_members(db, node)
        self.assertEqual(sub["provider_profiles"][0]["members"], ["first.example", "second.example"])
        node.pop("provider_balance_strategy")
        source["routing"]["balancers"][0]["selector"] = ["vpn-extra", "vpn-auto-2"]
        self.assertEqual(refresh(), ["extra.example", "second.example"])
        source["routing"]["balancers"].pop(0)
        self.assertEqual(refresh(), ["first.example", "second.example"])
        self.assertNotIn("provider_profile_tag_keys", node)
