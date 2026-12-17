"""Exercise the same compiler used by the lab and the actual panel generators."""

from copy import deepcopy
from pathlib import Path
import re
import runpy
import sys
import unittest

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path[:0] = [str(HERE), str(ROOT / "vendor/panel/panel")]

from fixtures import fixtures, inputs
from stage_t2 import prepare
from merge import merge, scoped
import provider_priority
import vpn_profile_runtime as runtime
from vpn_profile_config import compile_profile


def generated(strategy=None):
    """Compile the project's sanitized VLESS/REALITY subscription test vector."""
    source = runpy.run_path(str(ROOT / "tests/test_vpn_profile_config.py"))["profile"]()
    model = compile_profile(source)
    if strategy:
        model["balance_strategy"] = strategy
    name = "profile-test.1"
    proxy = {"name": name, "type": "socks5", "server": "127.0.0.1", "port": 18601, "udp": True}
    node = {"provider_profile": model, "proxy": proxy}
    channel = provider_priority.channel_route(node)
    config = runtime._config(model, proxy, Path("."), bittorrent=False)
    if not strategy:
        config["pool"] = runtime._pool(model, model["policy"]["candidate_tags"])
    rules, priorities, fallback = provider_priority.priority_rules(node, channel)
    main = {
        "mode": "rule", "rules": [*rules, fallback], "proxies": priorities,
        "dns": {"enhanced-mode": "fake-ip", "fake-ip-filter": ["MATCH,real-ip"]},
        "rule-providers": {"RULES": {"type": "file", "path": "./local.mrs"}},
        "proxy-providers": {"USER-MANAGED": {"type": "file", "path": "./user-proxies.yaml"},
                            "SRV": {"type": "file", "path": "./srv.yaml"}},
        "managed": {"proxies": [proxy, {**proxy, "name": "disabled", "port": 18602}]},
        "proxy-groups": [
            {"name": channel, "type": "select", "use": ["SRV", "USER-MANAGED"],
             "filter": "^" + re.escape(name) + "$"},
            {"name": "CHANNEL-other", "type": "select", "use": ["SRV", "USER-MANAGED"],
             "filter": "^other$"},
        ],
    }
    return main, {name: config}


class MergeTests(unittest.TestCase):
    def test_split_and_single_benchmarks_use_identical_routes(self):
        cases = fixtures()
        for count in (1, 2):
            expected, _ = inputs(count)
            for mode in ("split", "single"):
                self.assertEqual(cases[f"{mode}-{count}"]["rules"], expected["rules"])
        self.assertNotEqual(cases["switched"]["rules"], cases["split-2"]["rules"])
        self.assertEqual(cases["reduced"]["rules"], cases["single-2"]["rules"])

    def test_live_snapshot_limits_both_modes_to_one_test_client_and_host(self):
        _, profiles = inputs()
        profile = profiles["profile-a"]
        for i, server in enumerate(profile["proxies"]):
            server.update(type="vless", server=f"1.1.1.{i+1}")
        selected = {"proxies": deepcopy(profile["proxies"])}
        before = deepcopy((profile, selected))
        cases = prepare(profile, selected)
        self.assertEqual((profile, selected), before)
        self.assertEqual(cases["profile/pool"], selected)
        self.assertNotIn("pool", cases["profile/config"])
        self.assertEqual(cases["split/config"]["proxies"][0]["type"], "socks5")
        key = scoped("lab-t2", "profile-pool")
        payload = cases["single/config"]["proxy-providers"][key]["payload"]
        self.assertEqual(payload, [dict(p, name=scoped("lab-t2", p["name"]))
                                   for p in selected["proxies"]])
        for key in ("split/config", "single/config"):
            self.assertEqual(cases[key]["rules"], [
                "AND,((SRC-IP-CIDR,10.0.0.35/32),(DOMAIN,speedtest.wtnet.de)),CHANNEL-t2",
                "MATCH,REJECT"])
            self.assertEqual(cases[key]["external-controller"], "127.0.0.1:9090")
            self.assertEqual(cases[key]["lan-allowed-ips"], ["10.0.0.35/32", "127.0.0.1/32"])
        for update in ({"server": "127.0.0.1"}, {"server": "192.168.1.1"}, {"server": "224.0.0.1"},
                       {"dialer-proxy": "proxy-2"}, {"type": "http"}):
            with self.subTest(update=update):
                # Keep the pool consistent so merge's membership check cannot
                # conceal a missing restriction on the test endpoints.
                invalid_profile, invalid = deepcopy((profile, selected))
                invalid_profile["proxies"][0].update(update)
                invalid["proxies"][0].update(update)
                with self.assertRaises(ValueError):
                    prepare(invalid_profile, invalid)
        with self.assertRaises(ValueError):
            prepare(profile, {"proxies": selected["proxies"][:1]})

    def test_two_profiles_independent_and_reusable(self):
        main, profiles = inputs()
        before = deepcopy((main, profiles))
        result = merge(main, profiles)
        self.assertEqual((main, profiles), before)
        self.assertEqual(result["rules"], main["rules"])
        self.assertFalse(any(item["type"] == "socks5" for item in result["proxies"]))
        self.assertEqual(len({item["name"] for item in result["proxies"]}), 4)
        groups = {item["name"]: item for item in result["proxy-groups"]}
        for suffix, ports in (("a", [21001, 21002]), ("b", [21011, 21012])):
            name = "profile-" + suffix
            self.assertEqual(groups["CHANNEL-" + suffix.upper()]["proxies"], [name])
            self.assertEqual(groups[name]["strategy"], "round-robin")
            self.assertEqual(groups[name]["empty-fallback"], "REJECT")
            key, = groups[name]["use"]
            provider = result["proxy-providers"][key]
            self.assertEqual(provider["type"], "inline")
            self.assertFalse(provider["health-check"]["enable"])
            self.assertEqual([entry["port"] for entry in provider["payload"]], ports)
        profiles["profile-a"]["pool"]["proxies"].pop(0)
        reduced = merge(main, profiles)
        for name, count in (("profile-a", 1), ("profile-b", 2)):
            key = scoped(name, "profile-pool")
            self.assertEqual(len(reduced["proxy-providers"][key]["payload"]), count)
            self.assertEqual(len(result["proxy-providers"][key]["payload"]), 2)

    def test_panel_file_provider_and_priority_override(self):
        main, profiles = generated()
        name, = profiles
        result = merge(main, profiles)
        groups = {item["name"]: item for item in result["proxy-groups"]}
        priority = result["rules"][-1].split(",")[-1]
        self.assertTrue(priority.startswith("PROFILE-PRIORITY-"))
        self.assertEqual(groups[priority]["proxies"], [name])
        self.assertEqual(groups["CHANNEL-profile-test-1"]["proxies"], [name])
        self.assertEqual(groups["CHANNEL-other"]["use"], ["SRV"])
        self.assertNotIn("managed", result)
        self.assertNotIn("USER-MANAGED", result["proxy-providers"])
        self.assertFalse(any(item["type"] == "socks5" for item in result["proxies"]))
        for key in ("rules", "rule-providers", "dns"):
            self.assertEqual(result[key], main[key])
        self.assertTrue(any(item["name"].endswith("-PROFILE-OUT-1")
                            and item["name"].startswith("PROFILE-PRIORITY-")
                            for item in result["proxies"]))

    def test_native_groups_retain_strategy_and_check_policy(self):
        for strategy in ("url-test", "fallback", "consistent-hashing", "sticky-sessions"):
            with self.subTest(strategy=strategy):
                main, profiles = generated(strategy)
                name, = profiles
                original = profiles[name]["proxy-groups"][0]
                result = merge(main, profiles)
                group = next(group for group in result["proxy-groups"] if group["name"] == name)
                self.assertEqual(group, {**original, "name": name,
                                         "proxies": [scoped(name, key) for key in original["proxies"]]})

    def test_dialer_references_follow_their_profile(self):
        main, profiles = inputs()
        a = profiles["profile-a"]
        for item in (a["proxies"][0], a["pool"]["proxies"][0]):
            item["dialer-proxy"] = "proxy-2"
        result = merge(main, profiles)
        a_provider = result["proxy-providers"][scoped("profile-a", "profile-pool")]
        for item in (result["proxies"][0], a_provider["payload"][0]):
            self.assertEqual(item["dialer-proxy"], scoped("profile-a", "proxy-2"))

    def test_unsafe_changes_abort_without_mutating_sources(self):
        for label, change in (
                ("global", lambda main, profile: main.update(mode="global")),
                ("empty", lambda main, profile: profile["pool"]["proxies"].clear()),
                ("implicit direct", lambda main, profile: profile["pool"].update(proxies=[{"name":"x", "type":"direct"}])),
                ("missing", lambda main, profile: profile.pop("pool")),
                ("foreign member", lambda main, profile: profile["pool"]["proxies"][0].update(port=40000)),
                ("wrong port", lambda main, profile: profile["listeners"][0].update(port=9999)),
                ("duplicate port", lambda main, profile: profile["listeners"][0].update(port=18601)),
                ("wrong route", lambda main, profile: profile["listeners"][0].update(proxy="DIRECT")),
                ("private resolver", lambda main, profile: main.update(dns={"nameserver": ["tcp://127.0.0.1:10200"]})),
                ("wildcard", lambda main, profile: main["proxy-groups"][0].update({"include-all": True})),
                ("collision", lambda main, profile: main["proxies"].append(
                    {"name": scoped("profile-a", "proxy-1"), "type": "reject"})),
                ("other dialer", lambda main, profile: profile["proxies"][0].update({"dialer-proxy": "CHANNEL-B"})),
                ("credentials", lambda main, profile: main["proxies"][0].update(username="user")),
        ):
            with self.subTest(label=label):
                main, profiles = inputs()
                change(main, profiles["profile-a"])
                before = deepcopy((main, profiles))
                with self.assertRaises(ValueError):
                    merge(main, profiles)
                self.assertEqual((main, profiles), before)

    def test_provider_fallback_must_be_explicit(self):
        main, profiles = generated()
        name, = profiles
        for fallback in ("DIRECT", "REJECT"):
            model = {"policy": {"fallback_tag": "off"}, "proxies": {}, "fallback_target": fallback}
            profiles[name]["pool"] = runtime._pool(model, ())
            result = merge(main, profiles)
            provider = result["proxy-providers"][scoped(name, "profile-pool")]
            self.assertEqual(provider["payload"][0]["type"], fallback.lower())

    def test_unsupported_filter_is_not_silently_removed(self):
        main, profiles = generated()
        main["proxy-groups"][0]["filter"] = "^.*$"
        with self.assertRaises(ValueError):
            merge(main, profiles)


if __name__ == "__main__":
    unittest.main()
