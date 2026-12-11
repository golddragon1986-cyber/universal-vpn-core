"""Cross-check rendered membership, generated groups and scheduled profile selection."""
from copy import deepcopy
from pathlib import Path
import sys
import unittest
from unittest.mock import Mock, patch

PANEL = Path(__file__).resolve().parents[1] / "vendor/panel"
sys.path.insert(0, str(PANEL / "panel"))

import scheduler
import ui_i18n
import vpn_balancers as lb
import vpn_profile_runtime as runtime


def sample():
    tags = ["proxy", "proxy-2", "proxy-3", "proxy-4", "proxy-5", "proxy-6"]
    policy = {
        "candidate_tags": tags, "observe_tags": tags, "balancer_tag": "pick",
        "expected": 2, "max_rtt_ms": 1000, "baselines_ms": [150], "cost_by_tag": {},
        "fallback_tag": "proxy-2", "tolerance": 0.34,
        "probe": {"url": "https://probe.test/secret?token=redacted", "interval_seconds": 60,
                  "timeout_seconds": 4, "sampling": 3, "mode": "burst", "connectivity": ""},
    }
    sources = {tag: {"name": tag, "server": f"edge-{i}.example", "port": 443, "password": "do-not-export"}
               for i, tag in enumerate(tags)}
    return {"nodes": [
        {"proxy": {"name": "profile-auto"}, "source_label": "Авто <План>", "subscription": "sub",
         "provider_profile_key": "id", "provider_profile": {"policy": policy, "proxies": sources}},
        {"proxy": {"name": "FR"}, "balance": False}, {"proxy": {"name": "off"}}],
        "subscriptions": {"sub": {"name": "План", "provider_profiles": [{"route": "profile-auto"}]}},
        "balance_overrides": {"FR": True, "off": False}}


class PoolTests(unittest.TestCase):
    def test_import_resolves_only_the_named_group_and_refreshes_its_members(self):
        from test_vpn_profile_config import profile, vless
        from vpn_profile_config import compile_profile
        from profile_pool_settings import make_settings

        db = sample()
        node = db["nodes"][0]
        source = profile()
        # The first definition belongs to a different inbound. Only 'auto' is routed here.
        source["routing"]["balancers"].insert(0, {
            "tag": "elsewhere", "selector": ["vpn-"], "strategy": {"type": "leastLoad"}})
        source["routing"]["rules"].insert(0, {"inboundTag": ["other"], "balancerTag": "elsewhere"})
        node["provider_profile"] = compile_profile(source)
        node["provider_pool_settings"] = make_settings(node["provider_profile"], "auto", {
            "address": "https://check.example/path", "interval": 35, "mode": "simple",
            "expected": 1, "baselines": [], "fallback": "", "timeout_ms": 1250,
        })
        with patch.object(lb.manager, "read", return_value=db):
            before = lb.profile_settings("pool-profile-auto")
            self.assertEqual(before["group"], "auto")
            self.assertEqual(before["members"], ["vpn-auto-1", "vpn-auto-2"])
            source["outbounds"][1] = vless("vpn-auto-3", "next.example", 8443)
            node["provider_profile"] = compile_profile(source)
            after = lb.profile_settings("pool-profile-auto")
            self.assertNotEqual(before["baseline"], after["baseline"])
            self.assertEqual(after["members"], ["vpn-auto-3", "vpn-auto-2"])
            self.assertEqual(after["values"]["interval"], 35)
        model = runtime.connection_model(node)
        self.assertEqual(runtime.profile_model(node)["policy"], model["policy"])
        self.assertEqual(runtime._pool(model, ())["proxies"][0]["type"], "reject")
        self.assertEqual(node["provider_profile"]["fallback_target"], "DIRECT")
        instance = runtime._Instance(Path("."), "profile-auto", model, 18610, Mock(poll=Mock(return_value=None)))

        def cycle(key, task, execute, next_delay, alive):
            probe = task["steps"][0]["inputs"]
            self.assertEqual(probe["group"], "auto")
            self.assertNotIn("members", probe)
            self.assertEqual(task["profile_tags"], after["members"])
            self.assertEqual(task["interval"], 35)
            trace = scheduler.run(scheduler.validate(task, profile_pool=True), execute)
            self.assertEqual(trace[1]["output"]["selected"], ["vpn-auto-2"])

        with patch.object(scheduler.SCHEDULER, "run_profile", side_effect=cycle), \
                patch.object(runtime, "_delay", side_effect=lambda _, name, *args: 40 if name == "PROFILE-OUT-2" else 10) as delay, \
                patch.object(runtime, "_write"), patch.object(runtime, "_request"):
            runtime._observe(instance)
        self.assertCountEqual([c.args[1:] for c in delay.call_args_list], [
            ("PROFILE-OUT-2", "https://check.example/path", 1.25),
            ("PROFILE-OUT-3", "https://check.example/path", 1.25),
        ])

    def test_named_groups_with_identical_tags_are_scoped_to_the_profile(self):
        db = sample()
        other = deepcopy(db["nodes"][0])
        other["proxy"]["name"] = "profile-second"
        other["provider_profile_key"] = "second"
        other["provider_profile"]["policy"]["candidate_tags"] = ["proxy-4", "proxy-5"]
        db["nodes"].append(other)
        db["subscriptions"]["sub"]["provider_profiles"].append({"route": "profile-second"})
        with patch.object(lb.manager, "read", return_value=db):
            self.assertEqual(len(lb.profile_settings("pool-profile-auto")["members"]), 6)
            self.assertEqual(lb.profile_settings("pool-profile-second")["members"], ["proxy-4", "proxy-5"])
            self.assertNotIn("do-not-export", str(lb.profile_settings("pool-profile-auto")))
            self.assertNotIn("redacted", str(lb.profile_settings("pool-profile-auto")))

    def test_selection_rechecks_excluded_nodes_and_recovers_without_restarting(self):
        instance = runtime._Instance(Path("."), "profile-auto", sample()["nodes"][0]["provider_profile"],
                                     18610, Mock(poll=Mock(return_value=None)))
        delays = {}
        # Drive the actual two scheduled steps with deterministic completed rounds.
        def cycle(key, task, execute, next_delay, alive):
            self.assertEqual(key, "pool-profile-auto")
            self.assertNotIn("redacted", str(task))
            self.assertEqual(task["interval"], 60)
            self.assertEqual(next_delay(), 0)
            task = scheduler.validate(task, profile_pool=True)

            def measure(first, second, third):
                delays.update({"proxy": first, "proxy-2": second, "proxy-3": third})
                trace = scheduler.run(task, lambda t, params: execute(t, {**params, "force": True}))
                self.assertEqual([step["error"] for step in trace], ["", ""])
                self.assertEqual(len(trace[0]["output"]["results"]), 6)
                return set(trace[1]["output"]["selected"])

            both = {"proxy", "proxy-2"}
            self.assertEqual(measure(25, 50, 1000), both)
            self.assertEqual(measure(25, 50, 1000), both)
            self.assertEqual(measure(None, 50, 1000), both)
            self.assertEqual(measure(None, 50, 1000), {"proxy-2"})
            self.assertEqual(measure(25, 50, 1000), {"proxy-2"})
            self.assertEqual(measure(25, 50, 1000), both)
            # Low jitter under the baseline can enlarge the pool beyond the expected two.
            self.assertEqual(measure(25, 50, 75), both)
            self.assertEqual(measure(25, 50, 75), both)
            self.assertEqual(measure(25, 50, 75), {*both, "proxy-3"})
            self.assertEqual(measure(None, None, None), {*both, "proxy-3"})
            self.assertEqual(measure(None, None, None), {"proxy-2"})
            self.assertEqual(measure(25, None, None), {"proxy-2"})
            self.assertEqual(measure(25, None, None), {"proxy"})

        with patch.object(scheduler.SCHEDULER, "run_profile", side_effect=cycle), \
                patch.object(runtime, "_delay", side_effect=lambda home, name, url, timeout: delays.get(name)), \
                patch.object(runtime, "_write"), patch.object(runtime, "_request") as update:
            runtime._observe(instance)
        self.assertEqual(update.call_count, 6)
        instance.process.terminate.assert_not_called()

    def test_failed_reload_does_not_publish_unconfirmed_selection_and_retries(self):
        instance = runtime._Instance(Path("."), "profile-auto", sample()["nodes"][0]["provider_profile"],
                                     18610, Mock(poll=Mock(return_value=None)))
        def cycle(key, task, execute, next_delay, alive):
            task = scheduler.validate(task, profile_pool=True)
            error = scheduler.run(task, execute)[1]
            self.assertTrue(error["error"])
            self.assertEqual(instance.selected_tags, ("proxy-2",))
            probe.return_value = None
            for _ in range(2):
                result = scheduler.run(task, lambda t, params: execute(t, {**params, "force": True}))[1]
                self.assertEqual(result["output"]["selected"], ["proxy-2"])
            self.assertEqual(update.call_count, 2)

        with patch.object(scheduler.SCHEDULER, "run_profile", side_effect=cycle), \
                patch.object(runtime, "_delay", return_value=30) as probe, patch.object(runtime, "_write"), \
                patch.object(runtime, "_request", side_effect=[OSError(), {}]) as update:
            runtime._observe(instance)

    def test_render_uses_actual_pool_members_and_hides_secrets(self):
        db = sample()
        with patch.object(lb, "srv_names", return_value=["Legacy"]), \
                patch.object(runtime, "selected_pool_tags", return_value=("proxy-2",)), \
                patch.dict(scheduler.SCHEDULER.profile_tasks, {"pool-profile-auto": ({}, None)}):
            token = ui_i18n.LANGUAGE.set("en")
            try:
                page = lb.render(db=db)
            finally:
                ui_i18n.LANGUAGE.reset(token)
        shared = page.split('id="balancer-members-LOADBALANCE"', 1)[1].split("</tbody>", 1)[0]
        self.assertIn("Legacy", shared)
        self.assertIn("Авто &lt;План&gt;", shared)
        self.assertIn("FR", shared)
        self.assertNotIn("off", shared)
        self.assertEqual(page.count('data-balancer-task="pool-profile-auto"'), 1)
        self.assertNotIn("view_task=pool-profile-auto", page)
        self.assertEqual(page.count('data-pool-tag="'), 6)
        self.assertIn('data-pool-tag="proxy-2">In pool', page)
        self.assertIn("edge-5.example:443", page)
        self.assertNotIn("do-not-export", page)
        self.assertNotIn("redacted", page)
        self.assertNotIn("Удалить", page.split('<script', 1)[0])
        self.assertNotIn("value=\"delete\"", page)

    def test_wizard_and_non_provider_modes_do_not_load_the_task_editor(self):
        db = sample()
        with patch.object(scheduler.SCHEDULER, "snapshot", side_effect=AssertionError):
            wizard = lb.render(db=db, show_tasks=False)
            db["nodes"][0]["provider_balance_strategy"] = "round-robin"
            manual = lb.render(db=db)
        for page in (wizard, manual):
            self.assertNotIn('id="scheduler-dialog"', page)
            self.assertNotIn('data-balancer-task=', page)
        self.assertNotIn('tab=scheduler', wizard)
        self.assertIn('check_profile=profile-auto', manual)

    def test_shared_modes_round_trip_and_keep_independent_markers(self):
        source = (PANEL / "default-config.yaml").read_text(encoding="utf-8")
        text = source
        for strategy in (*lb.STRATEGIES, "round-robin"):
            db = {"loadbalance_strategy": strategy}
            text = lb.configure_shared_group(text, db)
            self.assertEqual(lb.configure_shared_group(text, db), text)
            block = text.split("  - name: LOADBALANCE\n")[1].split("  - name: TRANSIT")[0]
            self.assertEqual(block.count("url:"), 1)
            if strategy in ("url-test", "fallback"):
                self.assertIn("type: " + strategy, block)
                self.assertNotIn("strategy:", block)
            else:
                self.assertIn("strategy: " + strategy, block)
        self.assertEqual(text, source)

    def test_strategy_conflicts_and_restoring_the_provider(self):
        db = sample()
        key = "profile-auto"
        original = deepcopy(db)
        entry = {"baseline": lb._strategy_baseline(db, key), "strategy": "fallback"}
        db["nodes"][0]["provider_profile"]["policy"]["expected"] = 1
        with self.assertRaises(ValueError):
            lb.apply_strategies(db, {key: entry})
        db = deepcopy(original)
        self.assertEqual(lb.apply_strategies(db, {key: entry}), [db["nodes"][0]])
        lb.apply_strategies(db, {key: {"baseline": lb._strategy_baseline(db, key), "strategy": "provider"}})
        self.assertEqual(db, original)
        for k, strategy in [("FR", "url-test"), ("LOADBALANCE", "provider"), (key, "not-valid")]:
            with self.assertRaises(ValueError):
                lb.apply_strategies(db, {k: {"baseline": "old", "strategy": strategy}})

    def test_named_pools_get_independent_health_and_filtered_members(self):
        db = sample()
        row = {"name": "First", "members": ["sub:sub", "node:FR"], "strategy": "fallback"}
        db["balancers"] = {"BAL-1": row, "BAL-2": {**row, "conditions": {"exclude": ["fr"], "timeout": 3000}}}
        channels = {n["proxy"]["name"]: "CHANNEL-" + n["proxy"]["name"] for n in db["nodes"]}
        generated = {g["name"]: g for g in lb.policy_groups(db, channels)}
        self.assertIn("CHANNEL-FR", generated["BAL-1-POOL"]["proxies"])
        self.assertEqual(generated["BAL-2-POOL"]["proxies"], ["BAL-SUB-sub-BAL-2"])
        self.assertEqual(generated["BAL-SUB-sub-BAL-2"]["timeout"], 3000)
        self.assertNotEqual(generated["BAL-2-POOL"]["url"], generated["BAL-1-POOL"]["url"])
