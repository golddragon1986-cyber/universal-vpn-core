from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack, contextmanager, nullcontext
from copy import deepcopy
from pathlib import Path
import sys
import unittest
from unittest.mock import Mock, patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

import profile_pool_sources as sources
import profile_task_steps as steps
import scheduler
import vpn_profile_runtime as runtime


CHECK = {"profile": "pool-profile-demo", "group": "auto", "address": "",
         "mode": "burst", "sampling": 3, "timeout_ms": 1500}
RANK = {"probe_step": "probe", "expected": 1, "max_rtt_ms": 500, "tolerance": 34,
        "baselines": [], "costs": {}, "fallback": ""}


class ProfileTaskStepsTests(unittest.TestCase):
    def setUp(self):
        tags = list("abcdef")
        policy = {"balancer_tag": "auto", "candidate_tags": tags, "observe_tags": ["a"],
                  "expected": 1, "max_rtt_ms": 0, "baselines_ms": [], "cost_by_tag": {}, "tolerance": 0,
                  "fallback_tag": "reserve", "probe": {"url": "https://probe.test/secret?token=redacted",
                      "timeout_seconds": 5, "interval_seconds": 60, "mode": "burst", "sampling": 3}}
        other = {**policy, "balancer_tag": "country", "candidate_tags": ["a", "d"], "fallback_tag": "a"}
        self.model = {"policy": policy, "pool_groups": {"country": {"policy": other}},
                      "proxies": {tag: {"name": "out-" + tag, "type": "vless", "password": "do-not-export"}
                                  for tag in [*tags, "reserve"]}}
        name = "profile-demo"
        self.instance = runtime._Instance(Path("."), name, self.model, 18606, Mock(poll=Mock(return_value=None)))
        self.instance.selected_tags = ("f",)
        node = {"proxy": {"name": name}, "provider_profile_key": "id", "subscription": "sub",
                "provider_profile": self.model}
        self.db = {"nodes": [node], "subscriptions": {"sub": {"provider_profiles": [{"route": name}]}}}
        self.history = {}
        self.delays = {}
        stack = ExitStack()
        self.addCleanup(stack.close)
        stack.enter_context(patch.object(steps.proxy_manager, "read", return_value=self.db))
        stack.enter_context(patch.dict(runtime._INSTANCES, {name: self.instance}, clear=True))
        self.pin = stack.enter_context(patch.object(runtime, "manual_check", side_effect=lambda _: nullcontext()))
        self.delay = stack.enter_context(patch.object(
            runtime, "_delay", side_effect=lambda home, name, url, timeout: self.delays.get(name)))
        self.managed = stack.enter_context(patch.object(
            steps.proxy_manager, "delay", side_effect=lambda name, **_: self.delays.get(name, -1)))
        self.write = stack.enter_context(patch.object(runtime, "_write"))
        self.request = stack.enter_context(patch.object(runtime, "_request"))

    def tearDown(self):
        self.write.assert_not_called()
        self.request.assert_not_called()
        self.assertEqual(self.instance.selected_tags, ("f",))

    def run_steps(self, check=CHECK, rank=RANK):
        run = steps.ProfileRun(self.history, 60)
        return run.execute("probe", "profile_probe", check), run.execute("rank", "profile_rank", rank)

    def custom(self, *keys, parallel=4):
        return {**CHECK, "profile": "", "group": "", "sources": list(keys), "parallel": parallel}

    def add_profile(self, name):
        node = deepcopy(self.db["nodes"][0])
        node.update(proxy={"name": name}, provider_profile_key=name)
        self.db["nodes"].append(node)
        self.db["subscriptions"]["sub"]["provider_profiles"].append({"route": name})
        model = node["provider_profile"]
        return runtime._Instance(Path(name), name, model, 18607, Mock(poll=Mock(return_value=None)))

    def test_group_and_chips_share_a_concurrency_limit_and_skip_overlaps(self):
        self.db["nodes"].append({"proxy": {"name": "FL", "type": "vless"}, "balance": False})
        self.delays.update({"FL": 5, "out-a": 100, "out-d": 75})
        country = sources.group_key(CHECK["profile"], "country")
        a, d = (sources.server_key(CHECK["profile"], tag) for tag in "ad")
        fl = sources.server_key("", "FL")
        check = self.custom(country, a, fl, parallel=2)
        before = deepcopy(self.db)
        with patch.object(steps, "ThreadPoolExecutor", wraps=ThreadPoolExecutor) as executor:
            probe, ranked = self.run_steps(check, {**RANK, "expected": 2})
        executor.assert_called_once_with(max_workers=2)
        self.assertEqual(list(probe["results"]), [a, d, fl])
        self.assertEqual(ranked["selected"], [fl, d])
        self.assertEqual(self.delay.call_count, 2)
        neutral = steps.proxy_manager.TEST
        self.managed.assert_called_once_with("FL", url=neutral, timeout_ms=1500)
        self.assertTrue(all(call.args[2] == neutral for call in self.delay.call_args_list))
        self.assertEqual(self.db, before)
        for secret in ("do-not-export", "redacted"):
            self.assertNotIn(secret, repr((probe, ranked, self.history)))

    def test_private_address_is_limited_to_its_own_group_and_public_address_follows_feed(self):
        group = sources.group_key(CHECK["profile"], "country")
        self.run_steps(self.custom(group, parallel=1))
        original = self.model["policy"]["probe"]
        self.assertEqual(self.delay.call_args.args[2], original["url"])
        original["url"] = "https://probe.test/health"
        self.run_steps(self.custom(group, sources.server_key(CHECK["profile"], "e")))
        self.assertEqual(self.delay.call_args.args[2], original["url"])

    def test_several_profiles_with_same_raw_tag_are_checked_on_distinct_controllers(self):
        other = self.add_profile("profile-other")
        runtime._INSTANCES[other.name] = other
        tags = [sources.server_key("pool-" + key, "a") for key in ("profile-demo", other.name)]
        self.delay.side_effect = lambda home, name, *_: 23 if home == other.home else 100
        probe, ranked = self.run_steps(self.custom(*tags))
        self.assertEqual(list(probe["results"]), tags)
        self.assertEqual(ranked["selected"], [tags[1]])
        self.assertEqual({call.args[1] for call in self.delay.call_args_list}, {"out-a"})
        self.pin.assert_called_once_with(("profile-demo", other.name))
        self.assertEqual(other.selected_tags, ())

    def test_inactive_profiles_are_temporary_and_never_started_together(self):
        dormant = {name: self.add_profile(name) for name in ("profile-B", "profile-C")}
        key = self.instance.name
        selected = [sources.server_key("pool-" + name, "a") for name in ("profile-B", key, "profile-C")]

        @contextmanager
        def pin(names):
            self.assertEqual(set(runtime._INSTANCES), {key})
            needed = set(names) & dormant.keys()
            self.assertEqual(len(needed), 1)
            temporary, = needed
            with patch.dict(runtime._INSTANCES, {temporary: dormant[temporary]}):
                yield

        self.pin.side_effect = pin
        self.delays["out-a"] = 20
        probe, ranked = self.run_steps(self.custom(*selected))
        self.assertEqual(list(probe["results"]), selected)
        self.assertEqual(probe["successful_count"], 3)
        self.assertEqual(self.pin.call_count, 2)
        self.assertEqual(set(runtime._INSTANCES), {key})

    def test_exact_managed_copy_avoids_starting_idle_core_only_for_public_probe(self):
        source = self.add_profile("profile-idle")
        for tag in "ad":
            proxy = source.model["proxies"][tag]
            proxy.update(server=tag + ".test", port=443)
            self.db["nodes"].append({"subscription": "sub", "proxy": {**proxy, "name": "copy-" + tag}})
        group = sources.group_key("pool-profile-idle", "country")
        check = self.custom(group)
        self.delays["copy-d"] = 20
        probe, ranked = self.run_steps({**check, "address": "https://probe.test/health"})
        self.assertEqual(probe["successful_count"], 1)
        self.assertEqual(ranked["selected"], [sources.server_key("pool-profile-idle", "d")])
        self.pin.assert_not_called()
        self.assertEqual({call.args[0] for call in self.managed.call_args_list}, {"copy-a", "copy-d"})
        self.managed.reset_mock()
        with self.assertRaisesRegex(ValueError, "недоступен"):
            self.run_steps(check)
        self.pin.assert_called_once_with((source.name,))
        self.managed.assert_not_called()

    def test_individual_timeout_is_isolated_and_endpoint_replacement_invalidates_rank(self):
        self.db["nodes"] += [{"proxy": {"name": name, "type": "vless"}} for name in ("FL", "SV")]
        nodes = [sources.server_key("", name) for name in ("FL", "SV")]

        def delay(name, **kwargs):
            if name == "FL":
                raise TimeoutError("do-not-export")
            return 65

        self.managed.side_effect = delay
        check = self.custom(*nodes)
        probe, ranked = self.run_steps(check)
        self.assertEqual((probe["successful_count"], probe["failed_count"]), (1, 1))
        self.assertEqual(ranked["selected"], [nodes[1]])
        self.pin.assert_not_called()
        self.delay.assert_not_called()
        run = steps.ProfileRun(self.history, 60)
        run.execute("probe", "profile_probe", check)
        self.db["nodes"][-1]["proxy"]["server"] = "new.test"
        with self.assertRaisesRegex(ValueError, "изменилась"):
            run.execute("rank", "profile_rank", RANK)
        self.managed.side_effect = TimeoutError
        self.assertEqual(self.run_steps(check)[1]["selected"], [])
        self.db["nodes"].pop()
        with self.assertRaises(ValueError):
            self.run_steps(check)

    def test_ordinary_scheduler_validates_server_chips_and_rejects_unselected_weights(self):
        a, b = [sources.server_key(CHECK["profile"], tag) for tag in "ab"]
        task = scheduler.validate({"name": "Subset", "enabled": False, "interval": 60, "steps": [
            {"id": "probe", "template": "profile_probe", "inputs": self.custom(a), "next": "rank"},
            {"id": "rank", "template": "profile_rank", "inputs": {**RANK, "costs": {a: 1.2}}},
        ]})
        scheduler.check_profile_bindings(task)
        self.delays["out-a"] = 100
        trace = scheduler.run(task, Mock(), profile_run=steps.ProfileRun(self.history, 60))
        self.assertEqual(trace[1]["output"]["selected"], [a])
        task["steps"][1]["inputs"]["costs"] = {b: 1.2}
        with self.assertRaises(ValueError):
            scheduler.check_profile_bindings(task)

    def test_selected_group_uses_all_its_servers_and_no_other_outbounds(self):
        self.delays.update({"out-a": 150, "out-d": 20, "out-b": 10})
        before = deepcopy(self.db)
        check = {**CHECK, "group": "country", "address": "https://custom.test/ping"}
        probe, ranked = self.run_steps(check)
        self.assertEqual(list(probe["results"]), ["a", "d"])
        self.assertEqual((probe["time_ms"], probe["successful_count"], probe["failed_count"]), (20, 2, 0))
        self.assertEqual(ranked, {"success": True, "changed": True, "selected_count": 1, "selected": ["d"]})
        self.pin.assert_called_once_with(("profile-demo",))
        self.assertTrue(all(call.args[2:] == ("https://custom.test/ping", 1.5) for call in self.delay.call_args_list))
        self.assertEqual(self.db, before)

    def test_probe_concurrency_results_and_history_never_expose_credentials(self):
        self.delays["out-b"] = 20
        with patch.object(steps, "ThreadPoolExecutor", wraps=ThreadPoolExecutor) as executor:
            probe, ranked = self.run_steps()
        executor.assert_called_once_with(max_workers=4)
        self.assertEqual(probe["results"]["a"], {"success": False, "time_ms": -1})
        self.assertEqual((probe["successful_count"], probe["failed_count"]), (1, 5))
        self.assertEqual(ranked["selected"], ["b"])
        self.assertEqual(self.delay.call_args.args[2], self.model["policy"]["probe"]["url"])
        for secret in ("do-not-export", "redacted"):
            self.assertNotIn(secret, repr((probe, ranked, self.history)))

    def test_skipped_and_failed_probe_do_not_reuse_an_old_result(self):
        self.delays["out-a"] = 10
        self.run_steps()
        run = steps.ProfileRun(self.history, 60)
        with self.assertRaisesRegex(ValueError, "не выполнен"):
            run.execute("rank", "profile_rank", RANK)
        run.execute("probe", "profile_probe", CHECK)
        self.instance.stopped.set()
        with self.assertRaisesRegex(ValueError, "недоступен"):
            run.execute("probe", "profile_probe", CHECK)
        with self.assertRaisesRegex(ValueError, "не выполнен"):
            run.execute("rank", "profile_rank", RANK)

    def test_sampling_and_change_tracking_are_scoped_to_the_step(self):
        self.delays["out-a"] = 60
        self.assertTrue(self.run_steps()[1]["changed"])
        self.assertFalse(self.run_steps()[1]["changed"])
        self.delays.clear()
        run = steps.ProfileRun(self.history, 60)
        run.execute("probe", "profile_probe", CHECK)
        run.execute("second", "profile_probe", CHECK)
        self.assertEqual(run.execute("rank", "profile_rank", RANK)["selected"], ["a"])
        other = run.execute("another-rank", "profile_rank", {**RANK, "probe_step": "second"})
        self.assertEqual(other["selected_count"], 0)
        self.assertEqual(self.run_steps()[1], {"success": True, "changed": True, "selected_count": 0, "selected": []})

    def test_normal_scheduler_can_branch_on_calculated_selection_without_applying_it(self):
        task = scheduler.validate({"name": "Preview", "enabled": True, "interval": 60, "steps": [
            {"id": "probe", "template": "profile_probe", "inputs": CHECK, "next": "rank"},
            {"id": "rank", "template": "profile_rank", "inputs": RANK,
             "conditions": [{"output": "selected_count", "op": "gt", "value": 0, "next": "current"}]},
            {"id": "current", "template": "active_scenario", "inputs": {}},
        ]})
        self.delays["out-d"] = 20
        execute = Mock(return_value={"success": True})
        trace = scheduler.run(task, execute, profile_run=steps.ProfileRun(self.history, 60))
        self.assertEqual([row["step"] for row in trace], ["probe", "rank", "current"])
        self.assertEqual(trace[1]["output"]["selected"], ["d"])
        execute.assert_called_once_with("active_scenario", {})

    def test_endpoint_replacement_rejects_stale_measurements_and_bounds_history(self):
        self.delays["out-a"] = 60
        self.run_steps()
        run = steps.ProfileRun(self.history, 60)
        run.execute("probe", "profile_probe", CHECK)
        self.model["proxies"]["a"]["server"] = "new.test"
        with self.assertRaisesRegex(ValueError, "изменилась"):
            run.execute("rank", "profile_rank", RANK)
        self.delays.clear()
        self.assertEqual(self.run_steps()[1]["selected"], [])
        for i in range(5):
            self.model["proxies"]["a"]["server"] = f"edge-{i}.test"
            self.run_steps()
        self.assertEqual(len(self.history), 2)

    def test_unknown_group_or_foreign_tags_cannot_select_an_unrelated_server(self):
        with self.assertRaisesRegex(ValueError, "изменилась"):
            self.run_steps({**CHECK, "group": "removed"})
        self.delay.assert_not_called()
        for change in ({"costs": {"f": 10}}, {"fallback": "f"}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.run_steps({**CHECK, "group": "country"}, {**RANK, **change})

    def test_vpn_fallback_is_reported_but_builtin_routes_are_not_servers(self):
        probe, ranked = self.run_steps(rank={**RANK, "fallback": "reserve"})
        self.assertFalse(probe["success"])
        self.assertEqual(ranked["selected"], ["reserve"])
        for route in ("DIRECT", "REJECT"):
            self.model["policy"]["fallback_tag"] = route
            self.assertEqual(self.run_steps(rank={**RANK, "fallback": route})[1]["selected"], [])

    def test_connectivity_failure_does_not_count_as_an_endpoint_failure(self):
        self.model["policy"]["probe"]["connectivity"] = "https://control.test/"
        self.delays["out-d"] = 30
        self.run_steps()
        self.delays.clear()
        self.assertEqual(self.run_steps()[1]["selected"], ["d"])
        self.delays["DIRECT"] = 5
        self.assertEqual(self.run_steps()[1]["selected"], [])


if __name__ == "__main__":
    unittest.main()
