from copy import deepcopy
from pathlib import Path
import sys
import unittest


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

from profile_pool_settings import effective, make_settings, members, values
from vpn_profile_policy import rank_outbounds


def profile():
    return {
        "proxies": {tag: {"name": "proxy-" + tag, "type": "vless", "password": "private-key"}
                    for tag in ("b", "a", "c", "reserve")},
        "fallback_target": "proxy-reserve",
        "policy": {
            "balancer_tag": "auto", "candidate_tags": ["a", "b", "c"], "observe_tags": ["a", "b"],
            "expected": 2, "max_rtt_ms": 400, "tolerance": 0.25, "baselines_ms": [40, 100],
            "cost_by_tag": {"a": 2, "b": 3}, "fallback_tag": "reserve",
            "probe": {"url": "https://provider.test/check?token=private-key",
                      "connectivity": "https://provider.test/other?token=private-key",
                      "interval_seconds": 30, "timeout_seconds": 2.5, "sampling": 4, "mode": "burst"},
        },
    }


class ProfilePoolSettingsTests(unittest.TestCase):
    def test_group_scope_and_order_follow_current_outbounds(self):
        model = profile()
        model["policy"]["candidate_tags"] = ["a", "gone", "b", "b", "c"]
        self.assertEqual(members(model, "auto"), ["a", "b", "c"])
        self.assertEqual(members(model, "country"), [])
        self.assertEqual(members({}, ""), [])
        with self.assertRaises(ValueError):
            make_settings(model, "country", {})
        saved = make_settings(model, "auto", {"interval": 12})
        model["policy"]["balancer_tag"] = "country"
        self.assertIs(effective(model, saved), model["policy"])

    def test_public_values_hide_provider_credentials_and_allow_reset(self):
        model = profile()
        public = values(model["policy"])
        self.assertEqual((public["timeout_ms"], public["tolerance"], public["address"]), (2500, 25, ""))
        self.assertNotIn("private-key", str(public))
        self.assertIsNone(make_settings(model, "auto", public))
        self.assertIs(effective(model, None), model["policy"])
        public["costs"]["a"] = 4
        public["baselines"].append(640)
        self.assertEqual(model["policy"]["cost_by_tag"]["a"], 2)
        self.assertEqual(model["policy"]["baselines_ms"], [40, 100])
        self.assertEqual(values({})["address"], "")

    def test_local_changes_are_sparse_and_do_not_mutate_provider(self):
        model = profile()
        before = deepcopy(model)
        form = {**values(model["policy"]), "timeout_ms": 1250, "interval": 15.5, "mode": "simple",
                "expected": 1, "max_rtt_ms": 100, "tolerance": 12.5, "baselines": [],
                "costs": {"a": 2, "c": 1.5}, "fallback": "c", "address": "https://check.example/test"}
        settings = make_settings(model, "auto", form)
        self.assertEqual(settings["group"], "auto")
        self.assertEqual(settings["values"]["costs"], {"b": None, "c": 1.5})
        self.assertNotIn("sampling", settings["values"])
        self.assertNotIn("private-key", str(settings))
        current = effective(model, settings)
        self.assertEqual(values(current), form)
        self.assertEqual(current["probe"]["timeout_seconds"], 1.25)
        self.assertEqual(current["tolerance"], .125)
        self.assertEqual(rank_outbounds(current, {}, now=10), ("c",))
        self.assertEqual(rank_outbounds(current, {"a": [(8, 150)], "b": [(9, 20)]}, now=10), ("b",))
        self.assertEqual(model, before)

    def test_refresh_replaces_members_retains_new_weights_and_clamps_expected(self):
        model = profile()
        settings = make_settings(model, "auto", {"expected": 3, "costs": {"a": 2, "b": 6}, "fallback": "b"})
        model["proxies"].pop("b")
        model["policy"].update(candidate_tags=["c", "a"], cost_by_tag={"a": 8, "c": 7})
        model["policy"]["probe"]["url"] = "https://provider.test/new"
        current = effective(model, settings)
        self.assertEqual((current["expected"], current["candidate_tags"]), (2, ["c", "a"]))
        self.assertEqual(current["cost_by_tag"], {"a": 8, "c": 7})
        self.assertEqual(current["fallback_tag"], "reserve")
        self.assertEqual(current["probe"]["url"], "https://provider.test/new")
        self.assertEqual(values(current)["address"], "")

    def test_removed_local_reserve_never_falls_through_to_direct(self):
        model = profile()
        saved = make_settings(model, "auto", {"fallback": "b"})
        clear = make_settings(model, "auto", {"fallback": ""})
        model["policy"].update(candidate_tags=["a", "c"], fallback_tag="out")
        model["proxies"]["out"] = {"type": "direct"}
        model["fallback_target"] = "DIRECT"
        for settings in (saved, clear):
            current = effective(model, settings)
            self.assertTrue(current["reject_fallback"])
            self.assertEqual(current["fallback_tag"], "")
            self.assertEqual(rank_outbounds(current, {}, now=10), ())

    def test_malformed_inputs_are_not_accepted_as_provider_options(self):
        model = profile()
        for field, value in [("mode", "fastest"), ("interval", False), ("interval", 0), ("interval", float("inf")),
                             ("timeout_ms", 60001), ("timeout_ms", 1.5), ("sampling", 129), ("sampling", True),
                             ("expected", 4), ("expected", -1), ("tolerance", float("nan")), ("tolerance", 101),
                             ("max_rtt_ms", -1), ("baselines", [0]), ("baselines", [2] * 65), ("baselines", "1, 3"),
                             ("costs", {"a": False}), ("costs", {"absent": 2}), ("costs", {"b": -2}),
                             ("fallback", "DIRECT"), ("fallback", ["a"]), ("candidate_tags", ["custom"]),
                             ("probe", {"url": "http://localhost/"})]:
            with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                make_settings(model, "auto", {field: value})

    def test_administrator_probe_has_a_limited_url_format(self):
        model = profile()
        for url in ("file:///tmp/x", "https://user:pass@probe.test/", "http://probe.test/#fragment",
                    "https://probe.test:65536/", "http://localhost/", "https://127.1/", "http://127.0.0.1/",
                    "http://10.0.0.253/", "http://[::1]/", "http://[::ffff:192.168.3.4]/", "http://10.0.0.1.nip.local/",
                    "http://probe.test/\r\nX: key", "https://probe.test/%0D%0A", "https://probe.test/<script>",
                    "https://probe.test/" + "a" * 2048):
            with self.subTest(url=url[:60]), self.assertRaises(ValueError):
                make_settings(model, "auto", {"address": url})
        for url in ("https://probe.test/", "http://1.1.1.1:8080/health", "https://[2606:4700:4700::1111]/"):
            saved = make_settings(model, "auto", {"address": url})
            self.assertEqual(values(effective(model, saved))["address"], url)


if __name__ == "__main__":
    unittest.main()
