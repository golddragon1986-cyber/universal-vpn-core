from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack, nullcontext
from copy import deepcopy
from pathlib import Path
import sys
import unittest
from unittest.mock import Mock, patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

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
        self.write = stack.enter_context(patch.object(runtime, "_write"))
        self.request = stack.enter_context(patch.object(runtime, "_request"))

    def tearDown(self):
        self.write.assert_not_called()
        self.request.assert_not_called()
        self.assertEqual(self.instance.selected_tags, ("f",))

    def run_steps(self, check=CHECK, rank=RANK):
        run = steps.ProfileRun(self.history, 60)
        return run.execute("probe", "profile_probe", check), run.execute("rank", "profile_rank", rank)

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
