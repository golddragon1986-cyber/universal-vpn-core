from pathlib import Path
import sys
import unittest
from urllib.parse import urldefrag

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

import balancer_conditions as conditions


class BalancerConditionsTests(unittest.TestCase):
    def setUp(self):
        self.db = {
            "subscriptions": {"s": {"name": "Sub"}},
            "nodes": [
                {"proxy": {"name": "local"}, "subscription": "s", "source_label": "Sweden"},
                {"proxy": {"name": "b"}, "subscription": "s", "source_label": "SE-test", "balance": False},
                {"proxy": {"name": "c"}, "subscription": "s", "provider_scenario": {"name": "Запасной"}},
                {"proxy": {"name": "d"}, "subscription": "s", "stale": True},
                {"proxy": {"name": "e"}, "subscription": "s"},
            ],
            "balance_overrides": {"e": False},
        }
        self.channels = {name: "CHANNEL-" + name for name in ("local", "b", "c", "d", "e")}
        self.row = {"members": ["node:e", "sub:s", "node:b", "node:b", "node:d", "node:removed", "sub:old"]}

    def test_legacy_defaults_keep_explicit_disabled_members_and_shared_pools(self):
        for data in ({}, {"check_interval": ["120"], "check_timeout": ["5"], "include": [" , "]}):
            self.assertEqual(conditions.parse(data), {})
        members, pools = conditions.pool_members(self.db, "A", self.row, self.channels)
        self.assertEqual(members, ["CHANNEL-e", "BAL-SUB-s", "CHANNEL-b"])
        self.assertEqual(pools, {"BAL-SUB-s": ["CHANNEL-local", "CHANNEL-c"]})
        self.assertEqual(conditions.health("A", self.row),
                         {"url": conditions.TEST, "interval": 120, "timeout": 5000,
                          "expected-status": 204, "lazy": True})

    def test_enabled_only_honors_overrides_for_explicit_members_and_subscriptions(self):
        self.db["balance_overrides"]["b"] = True
        self.row["conditions"] = conditions.parse({"enabled_only": ["1"]})
        members, pools = conditions.pool_members(self.db, "B", self.row, self.channels)
        self.assertEqual(members, ["BAL-SUB-s-B", "CHANNEL-b"])
        self.assertEqual(pools, {"BAL-SUB-s-B": ["CHANNEL-local", "CHANNEL-b", "CHANNEL-c"]})

    def test_include_is_literal_and_case_insensitive_exclude_wins(self):
        self.row["conditions"] = conditions.parse({"include": [" sWe, зАпАс ,SE-, "], "exclude": ["TeST"]})
        members, pools = conditions.pool_members(self.db, "A", self.row, self.channels)
        self.assertEqual(members, ["BAL-SUB-s-A"])
        self.assertEqual(pools[members[0]], ["CHANNEL-local", "CHANNEL-c"])
        self.row["conditions"] = conditions.parse({"include": [".*"]})
        self.assertEqual(conditions.pool_members(self.db, "B", self.row, self.channels), ([], {}))
        self.assertTrue(conditions.eligible(self.db["nodes"][0], self.db, {"include": ["LOC"]}))

    def test_group_health_and_nested_pools_are_isolated_by_balancer(self):
        self.row["conditions"] = conditions.parse({"check_interval": ["30"], "check_timeout": ["4"]})
        checks = [conditions.health(key, self.row) for key in ("A", "B")]
        self.assertNotEqual(checks[0]["url"], checks[1]["url"])
        self.assertEqual(urldefrag(checks[0]["url"]).url, conditions.TEST)
        self.assertEqual((checks[0]["timeout"], checks[0]["interval"], checks[0]["lazy"]), (4000, 30, False))
        groups = [conditions.pool_members(self.db, key, self.row, self.channels)[1] for key in ("A", "B")]
        self.assertTrue(groups[0].keys().isdisjoint(groups[1]))
        self.assertEqual(list(groups[0].values()), list(groups[1].values()))

    def test_form_roundtrip_and_validation(self):
        raw = {"include": ['a"<b'], "enabled_only": ["1"], "check_interval": ["45"], "check_timeout": ["7"]}
        rendered = conditions.fields({"conditions": conditions.parse(raw)})
        self.assertIn('value="a&quot;&lt;b"', rendered)
        self.assertIn('value="1" checked', rendered)
        self.assertIn('value="45" required', rendered)
        self.assertIn('value="7" required', rendered)
        for invalid in ({"include": ["x" * 257]}, {"exclude": ["x\n"]}, {"check_timeout": ["0"]},
                        {"check_interval": ["9"]}, {"check_interval": ["x"]}, {"check_timeout": ["61"]},
                        {"check_interval": ["15"], "check_timeout": ["15"]}):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                conditions.parse(invalid)
