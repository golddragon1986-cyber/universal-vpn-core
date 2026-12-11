from copy import deepcopy
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

import profile_pool_sources as sources
import proxy_manager
from vpn_subscriptions import identity


OWNER = "pool-profile-auto"
RIGA = "pool-profile-riga"


def endpoint(name, host):
    return {"type": "vless", "name": name, "server": host + ".example", "port": 443, "uuid": "private-key-123"}


def profile(route, label, tags):
    proxies = {tag: endpoint(f"PROFILE-OUT-{i}", route + "-" + tag) for i, tag in enumerate(tags, 1)}
    policy = {**sources.defaults(), "balancer_tag": "pick" if len(tags) > 1 else "", "candidate_tags": tags,
              "observe_tags": tags, "cost_by_tag": {tags[-1]: 1.5}, "fallback_tag": tags[0]}
    policy["probe"]["url"] = "https://probe.test/secret?token=redacted"
    return {"subscription": "sub", "provider_profile_key": route, "source_label": label,
            "proxy": {"name": route, "type": "socks5", "server": "127.0.0.1", "port": 18601},
            "provider_profile": {"proxies": proxies, "policy": policy}}


class PoolSourcesTests(unittest.TestCase):
    def setUp(self):
        self.home = profile("profile-auto", "Auto", ["proxy", "proxy-2"])
        self.riga = profile("profile-riga", "Riga", ["proxy", "proxy-2"])
        self.riga["balance"] = False
        self.db = {"nodes": [self.home, self.riga, {"proxy": endpoint("FL", "fl")}],
                   "subscriptions": {"sub": {"name": "Plan", "provider_profiles": [
                       {"route": "profile-auto"}, {"route": "profile-riga"}]}}}
        self.pick = sources.group_key(OWNER, "pick")
        self.foreign = sources.group_key(RIGA, "pick")
        self.direct = sources.server_key("", "FL")
        self.enterContext(patch.object(proxy_manager, "read", side_effect=AssertionError))

    def test_owner_keeps_its_tags_and_names_and_equally_named_foreign_tags_are_distinct(self):
        before = deepcopy(self.db)
        data = sources.catalog(self.db, OWNER)
        self.assertNotIn("private-key", str(data))
        self.assertNotIn("redacted", str(data))
        self.assertNotIn("profile-riga-proxy.example", str(data))
        first, second, shared = data["groups"]
        self.assertEqual((first["key"], second["key"]), (self.pick, self.foreign))
        self.assertEqual(first["members"], ["proxy", "proxy-2"])
        self.assertEqual(second["members"], [sources.server_key(RIGA, tag) for tag in first["members"]])
        self.assertEqual(second["defaults"]["costs"], {second["members"][1]: 1.5})
        self.assertEqual(second["defaults"]["fallback"], second["members"][0])
        self.assertEqual(shared["members"], [*first["members"], self.direct])
        self.assertEqual(shared["defaults"]["address"], "https://www.gstatic.com/generate_204")
        self.assertEqual(sources.policy_for_group(self.db, self.foreign), self.riga["provider_profile"]["policy"])
        self.assertIsNone(sources.policy_for_group(self.db, shared["key"]))
        result = sources.resolve(self.db, OWNER, [self.foreign, sources.server_key(OWNER, "proxy-2"),
                                                  self.pick, self.direct, shared["key"], self.pick])
        self.assertEqual(list(result), [*second["members"], "proxy-2", "proxy", self.direct])
        self.assertEqual(result["proxy"]["proxy"], self.home["provider_profile"]["proxies"]["proxy"])
        self.assertEqual(len({entry["proxy"]["name"] for entry in result.values()}), len(result))
        foreign = result[second["members"][0]]
        self.assertEqual((foreign["profile"], foreign["raw"], foreign["name"]), (RIGA, "proxy", "Riga · proxy"))
        self.assertEqual(foreign["proxy"]["server"], "profile-riga-proxy.example")
        self.assertEqual(self.db, before)

    def test_alternate_groups_overlap_once_and_follow_subscription_updates(self):
        model = self.home["provider_profile"]
        other = {**model["policy"], "balancer_tag": "backup", "candidate_tags": ["proxy-2", "new"]}
        model["proxies"]["new"] = endpoint("PROFILE-OUT-3", "new")
        model["pool_groups"] = {"backup": {"policy": other}}
        key = sources.group_key(OWNER, "backup")
        self.assertEqual(sources.policy_for_group(self.db, key), other)
        self.assertEqual(list(sources.resolve(self.db, OWNER, [key, self.pick])), ["proxy-2", "new", "proxy"])
        self.assertEqual(len(sources.resolve(self.db, "", [key, self.pick, self.foreign])), 5)
        model["proxies"]["new"]["server"] = "replaced.example"
        other["candidate_tags"] = ["new", "proxy"]
        result = sources.resolve(self.db, OWNER, [key])
        self.assertEqual(list(result), ["new", "proxy"])
        self.assertEqual(result["new"]["proxy"]["server"], "replaced.example")

    def test_old_feed_with_physical_copies_and_a_single_endpoint(self):
        single = profile("profile-single", "Sweden", ["proxy"])
        self.db["nodes"].append(single)
        self.db["subscriptions"]["sub"]["provider_profiles"].append({"route": "profile-single"})
        for node in [self.home, single]:
            node["provider_profile_member_keys"] = []
            for raw, proxy in node["provider_profile"]["proxies"].items():
                key = identity(proxy)
                node["provider_profile_member_keys"].append(key)
                self.db["nodes"].append({"proxy": {**proxy, "name": node["source_label"] + "-" + raw},
                                         "subscription": "sub", "source_label": node["source_label"],
                                         "source_key": key, "balance": False})
        data = sources.catalog(self.db, OWNER)
        self.assertEqual(len(data["servers"]), 6)
        sweden, = [s for s in data["servers"] if s["name"] == "Sweden"]
        self.assertEqual((sweden["profile"], sweden["raw"]), ("", "Sweden-proxy"))
        loaded = sources.resolve(self.db, OWNER, [self.pick, sweden["key"]])
        self.assertEqual(len(loaded), 3)
        self.assertEqual(loaded["proxy"]["node"], "Auto-proxy")
        self.assertEqual(loaded["proxy"]["proxy"]["name"], "PROFILE-OUT-1")
        self.db["nodes"][-1]["stale"] = True
        data = sources.catalog(self.db, OWNER)
        sweden, = [s for s in data["servers"] if s["name"] == "Sweden"]
        self.assertEqual(sweden["profile"], "pool-profile-single")

    def test_stored_tag_map_never_replaces_a_local_edit_or_distinct_subscription(self):
        peer = self.home["provider_profile"]["proxies"]["proxy"]
        self.home["provider_profile_tag_keys"] = {"proxy": "key"}
        copied = {"proxy": {**peer, "name": "A"}, "source_key": "key", "subscription": "sub"}
        self.db["nodes"].extend([copied, {**copied, "proxy": {**peer, "name": "B"}, "subscription": "other"}])
        self.assertEqual(len(sources.catalog(self.db)["servers"]), 6)
        copied["proxy"]["uuid"] = "different-key"
        self.assertEqual(len(sources.catalog(self.db)["servers"]), 7)
        self.assertNotIn("node", sources.resolve(self.db, OWNER, [self.pick])["proxy"])

    def test_custom_balancer_filters_use_physical_members_without_following_fallback_or_task_cycles(self):
        self.home["provider_pool_settings"] = {"sources": [sources.group_key("", "BAL-my")]}
        self.db["balancers"] = {"BAL-my": {"name": "My pool", "members": ["sub:sub", "node:FL", "node:profile-riga"],
                                          "failure": "LOADBALANCE", "conditions": {"exclude": ["Riga"]}}}
        key = sources.group_key("", "BAL-my")
        self.assertEqual(list(sources.resolve(self.db, OWNER, [key])), ["proxy", "proxy-2", self.direct])
        self.db["balance_overrides"] = {"profile-auto": False}
        self.assertEqual(list(sources.resolve(self.db, OWNER, [key])), [self.direct])

    def test_unavailable_invalid_and_recursive_sources_are_rejected(self):
        for suffix, attrs in enumerate([{"type": "direct"}, {"type": "reject"}, {"dialer-proxy": "FL"},
                                        {"server": "localhost"}, {"server": "127.0.0.1"}, {"server": "::1"}]):
            self.db["nodes"].append({"proxy": {**endpoint("bad" + str(suffix), "bad"), **attrs}})
        for flag in [{"client": "xray"}, {"client": "sing-box"}, {"stale": True}, {"replacement_for": "FL"}]:
            self.db["nodes"].append({"proxy": endpoint("bad-" + str(len(self.db["nodes"])), "bad"), **flag})
        self.assertEqual(len(sources.catalog(self.db)["servers"]), 5)
        self.riga["stale"] = True
        for keys in [[], [self.foreign], ["unknown", self.pick], [self.pick, {}], None, self.pick]:
            with self.subTest(keys=keys), self.assertRaises(ValueError):
                sources.resolve(self.db, OWNER, keys)
