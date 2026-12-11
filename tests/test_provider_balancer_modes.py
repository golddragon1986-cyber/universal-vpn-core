from copy import deepcopy
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

import vpn_profile_runtime as runtime


def profile(strategy="provider"):
    return {
        "provider_balance_strategy": strategy,
        "proxy": {"name": "local-profile", "port": 18601},
        "provider_profile": {
            "policy": {
                "balancer_tag": "provider-pool", "candidate_tags": ["b", "a"],
                "observe_tags": ["a", "b"], "fallback_tag": "reserve",
                "expected": 1, "max_rtt_ms": 0, "tolerance": 0,
                "cost_by_tag": {}, "baselines_ms": [],
                "probe": {"url": "https://probe.test/", "interval_seconds": 30,
                          "timeout_seconds": 1.5, "sampling": 1, "mode": "standard",
                          "connectivity": ""},
            },
            "proxies": {tag: {"name": "PROFILE-OUT-" + tag, "type": "direct"}
                        for tag in ("a", "b", "reserve")},
            "rules": ["DOMAIN,example.test,PROFILE-OUT-reserve"],
            "default_target": runtime.POOL_GROUP,
            "fallback_target": "PROFILE-OUT-reserve",
        },
    }


class ProviderBalancerModesTests(unittest.TestCase):
    def test_native_groups_use_all_candidates_in_order_without_rewriting_provider(self):
        for strategy in ("round-robin", "consistent-hashing", "sticky-sessions", "url-test", "fallback"):
            node = profile(strategy)
            saved = deepcopy(node)
            for builder in (runtime.profile_model, runtime.connection_model):
                with self.subTest(strategy=strategy, builder=builder.__name__), tempfile.TemporaryDirectory() as folder:
                    home = Path(folder)
                    model = builder(node)
                    runtime._prepare(home, model, node["proxy"], bittorrent=False)
                    cfg = json.loads((home / "config.json").read_bytes())
                    group, = cfg["proxy-groups"]
                    self.assertEqual(group["name"], runtime.POOL_GROUP)
                    self.assertEqual(group["proxies"], ["PROFILE-OUT-b", "PROFILE-OUT-a"])
                    self.assertEqual(group["url"], "https://probe.test/")
                    self.assertEqual((group["interval"], group["timeout"], group["lazy"]), (30, 1500, False))
                    if strategy in ("url-test", "fallback"):
                        self.assertEqual(group["type"], strategy)
                        self.assertNotIn("strategy", group)
                    else:
                        self.assertEqual((group["type"], group["strategy"]), ("load-balance", strategy))
                    self.assertNotIn("proxy-providers", cfg)
                    self.assertFalse((home / "pool.json").exists())
                    self.assertEqual(len(cfg["proxies"]), 3)
                    self.assertEqual(len(cfg["rules"]), 2 if builder is runtime.profile_model else 1)
                    self.assertEqual(node, saved)

    def test_provider_mode_and_single_node_keep_original_config(self):
        node = profile()
        original = runtime.profile_model(node)
        self.assertIs(original, node["provider_profile"])
        del node["provider_balance_strategy"]
        self.assertEqual(runtime.profile_model(node), original)
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder)
            runtime._prepare(home, original, node["proxy"], bittorrent=False)
            self.assertEqual(json.loads((home / "pool.json").read_bytes()), runtime._pool(original, ()))
        node["provider_balance_strategy"] = "fallback"
        original["policy"].update(candidate_tags=["a"], balancer_tag="", observe_tags=[])
        self.assertNotIn("balance_strategy", runtime.connection_model(node))
        self.assertIs(runtime.profile_model(node), original)

    def test_invalid_strategy_and_unknown_candidates_are_not_silently_substituted(self):
        with self.assertRaises(ValueError):
            runtime.connection_model(profile("unknown"))
        model = runtime.connection_model(profile("round-robin"))
        model["policy"]["candidate_tags"].append("missing")
        with self.assertRaises(ValueError):
            runtime._native_pool(model)

    def test_strategy_validation_needs_no_scenario_or_geodata(self):
        node = profile("url-test")
        node["provider_scenario_ref"] = "unused-in-transport-mode"
        with patch.object(runtime, "_validate_profile_model") as check:
            runtime.validate_connection_models([node])
        check.assert_called_once_with(runtime.connection_model(node), node["proxy"])
        self.assertEqual(check.call_args.args[0]["balance_strategy"], "url-test")

    def test_switching_and_reverting_rebuilds_only_changed_generations(self):
        node = profile()

        def launch(home, name, model, port, **kwargs):
            return runtime._Instance(home, name, model, port, Mock(poll=Mock(return_value=None)))

        with (tempfile.TemporaryDirectory() as folder, patch.object(runtime, "ROOT", Path(folder)),
              patch.dict(runtime._INSTANCES, {}, clear=True), patch.object(runtime, "_check_config"),
              patch.object(runtime, "_launch", side_effect=launch) as started, patch.object(runtime, "_stop")):
            for strategy in ("provider", "url-test", "url-test", "provider"):
                node["provider_balance_strategy"] = strategy
                runtime.ensure(node, include_scenario=False)
            self.assertEqual(started.call_count, 3)
            first, second, third = (call.args[0] for call in started.call_args_list)
            self.assertEqual(first, third)
            self.assertNotEqual(first, second)

    def test_controller_snapshot_is_local_and_tracks_native_selection(self):
        for strategy in ("round-robin", "url-test", "fallback"):
            with self.subTest(strategy=strategy):
                model = runtime.connection_model(profile(strategy))
                instance = runtime._Instance(Path("."), "active", model, 18601, Mock(poll=Mock(return_value=None)))
                data = {"PROFILE-OUT-a": {"alive": True}, "PROFILE-OUT-b": {"alive": True},
                        "PROFILE-OUT-reserve": {"alive": True}, runtime.POOL_GROUP: {"now": "PROFILE-OUT-a"}}

                def status(home, method, path, timeout):
                    self.assertEqual((method, path), ("GET", "/proxies"))
                    instance.stopped.set()
                    return {"proxies": data}

                with (patch.object(runtime, "_request", side_effect=status), patch.object(runtime, "_delay") as delay,
                      patch.dict(runtime._INSTANCES, {"active": instance})):
                    runtime._observe(instance)
                    delay.assert_not_called()
                    self.assertEqual(runtime.selected_pool_tags("active"), ())
                    instance.stopped.clear()
                    expected = ("b", "a") if strategy == "round-robin" else ("a",)
                    self.assertEqual(runtime.selected_pool_tags("active"), expected)
                    data["PROFILE-OUT-a"]["extra"] = {"https://probe.test/": {"alive": False}}
                    self.assertEqual(runtime._native_tags(model, data), ("b",) if strategy == "round-robin" else ())
                    instance.process.poll.return_value = 1
                    self.assertEqual(runtime.selected_pool_tags("active"), ())

    def test_provider_selection_published_only_after_successful_reload(self):
        for success in (True, False):
            with self.subTest(success=success), tempfile.TemporaryDirectory() as folder:
                model = runtime.connection_model(profile())
                instance = runtime._Instance(Path(folder), "active", model, 18601, Mock(poll=Mock(return_value=None)))

                def update(*_args):
                    instance.stopped.set()
                    if not success:
                        raise OSError("controller unavailable")

                with (patch.object(runtime, "_request", side_effect=update), patch.object(runtime, "_delay", return_value=15),
                      patch.object(runtime, "rank_outbounds", return_value=("b",)), patch.object(runtime._LOG, "warning")):
                    runtime._observe(instance)
                self.assertEqual(instance.selected_tags, ("b",) if success else ("reserve",))


if __name__ == "__main__":
    unittest.main()
