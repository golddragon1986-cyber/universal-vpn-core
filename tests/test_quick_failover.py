import sys
import tempfile
import unittest
from pathlib import Path
from threading import Lock
from types import SimpleNamespace
from unittest.mock import Mock, patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import quick_failover
import scheduler
import configuration_draft
import scenario_panel
from ui_i18n import text


PRIMARY = "LOADBALANCE"
RESERVE = "CHANNEL-riga"
EXTERNAL = "https://check.example/generate_204"
CONTROL = "https://local.example/"
OPTIONS = {
    "enabled": True, "primary_scenario": "blocked", "primary_route": PRIMARY,
    "reserve_scenario": "whitelist", "reserve_route": RESERVE, "address": EXTERNAL,
    "control_address": CONTROL, "interval": 120, "timeout_seconds": 5, "retries": 4,
}
SETTINGS = {"main_proxy": PRIMARY, "quick_scenario": "blocked"}
ROUTES = [PRIMARY, RESERVE, "DIRECT"]


class QuickFailoverTests(unittest.TestCase):
    def run_task(self, scenario, results=(), change_ok=True):
        hits = []
        health = iter(results)

        def execute(template, inputs):
            if template == "active_scenario":
                return {"scenario": scenario}
            if template == "check":
                hits.append(("check", inputs["address"], inputs["routes"] or inputs["channels"]))
                return {"success": next(health)}
            hits.append((template, inputs))
            return {"success": change_ok}

        scheduler.run(quick_failover.build_task(SETTINGS, ROUTES, OPTIONS), execute)
        return hits

    def test_primary_scenario_requires_direct_outage_and_two_successful_checks(self):
        direct = ("check", EXTERNAL, ["DIRECT"])
        control = ("check", CONTROL, ["DIRECT"])
        reserve = ("check", EXTERNAL, ["riga"])
        self.assertEqual(self.run_task("blocked", [True]), [direct])
        self.assertEqual(self.run_task("blocked", [False, False]), [direct, control])
        self.assertEqual(self.run_task("blocked", [False, True, False]), [direct, control, reserve])
        expected = [direct, control, reserve, ("channel", {"route": RESERVE})]
        self.assertEqual(self.run_task("blocked", [False, True, True], change_ok=False), expected)
        self.assertEqual(self.run_task("blocked", [False, True, True]),
                         [*expected, ("scenario", {"scenario": "whitelist"})])

    def test_reserve_scenario_waits_for_direct_and_primary_recovery(self):
        direct = ("check", EXTERNAL, ["DIRECT"])
        primary = ("check", EXTERNAL, [PRIMARY])
        self.assertEqual(self.run_task("custom"), [])
        self.assertEqual(self.run_task("whitelist", [False]), [direct])
        self.assertEqual(self.run_task("whitelist", [True, False]), [direct, primary])
        self.assertEqual(self.run_task("whitelist", [True, True]),
                         [direct, primary, ("channel", {"route": PRIMARY}), ("scenario", {"scenario": "blocked"})])

    def test_rejects_stale_configuration_and_unknown_reserve(self):
        for change in ({"primary_route": RESERVE}, {"reserve_route": "CHANNEL-missing"},
                       {"reserve_scenario": "blocked"}, {"address": "invalid"}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                quick_failover.build_task(SETTINGS, ROUTES, {**OPTIONS, **change})

    def test_apply_registers_only_after_success_and_updates_one_existing_task(self):
        def complete(*args, finalize=None):
            finalize()
            return "Применено."

        fixture = scheduler.Scheduler()
        with tempfile.TemporaryDirectory() as directory, \
                patch.object(scheduler, "FILE", Path(directory) / "tasks.json"), \
                patch.object(scheduler, "write", side_effect=Path.write_bytes), \
                patch.object(scheduler, "SCHEDULER", fixture), \
                patch("routing_panel.read_settings", return_value=SETTINGS), \
                patch("routing_panel.available_main_routes", return_value=ROUTES), \
                patch("routing_panel.global_info", return_value={"now": PRIMARY}), \
                patch("configuration_draft.load", return_value={"files": {}, "revision": 0}), \
                patch("configuration_draft.apply") as apply:
            fixture.initialize_vpn_health(EXTERNAL)
            apply.side_effect = ValueError("Конфигурация отклонена")
            with self.assertRaisesRegex(ValueError, "Конфигурация отклонена"):
                quick_failover.apply_configuration(OPTIONS, lambda _: None, None, 1, 0)
            self.assertEqual(set(fixture.read()), {scheduler.VPN_HEALTH_TASK_ID})

            apply.side_effect = complete
            for interval in (120, 60, 60):
                quick_failover.apply_configuration({**OPTIONS, "interval": interval}, lambda _: None, None, 2, 0)
            tasks = fixture.read()
            key = scheduler.QUICK_SETUP_FAILOVER_TASK_ID
            self.assertEqual(set(tasks), {key, scheduler.VPN_HEALTH_TASK_ID})
            self.assertEqual(tasks[key]["interval"], 60)
            self.assertEqual(tasks[key]["revision"], 2)
            self.assertEqual(fixture.snapshot()["scenario_pair"],
                             {"primary": "blocked", "reserve": "whitelist", "enabled": True})

            apply.side_effect = None
            apply.return_value = "Применено."
            quick_failover.apply_configuration({"enabled": False}, lambda _: None, None, 3, 0)
            self.assertEqual(fixture.read(), tasks)

    def test_apply_requires_current_revision_even_without_other_configuration_changes(self):
        finalize = Mock()
        with patch.object(configuration_draft, "load", return_value={"files": {}, "revision": 4}):
            with self.assertRaises(ValueError):
                configuration_draft.apply(revision=3, finalize=finalize)
            finalize.assert_not_called()
            configuration_draft.apply(revision=4, finalize=finalize)
        finalize.assert_called_once()

    def test_wizard_task_does_not_change_route_during_pending_configuration(self):
        queue = SimpleNamespace(mutation_lock=Lock())
        with patch.object(configuration_draft, "status", return_value={"pending": True}), \
                patch("task_templates.change_main_route") as change:
            with self.assertRaisesRegex(ValueError, "черновика"):
                scheduler.execute_template("channel", {"route": RESERVE}, queue, None, require_clean_draft=True)
            change.assert_not_called()
            scheduler.execute_template("channel", {"route": RESERVE}, queue, None)
            change.assert_called_once_with(RESERVE)

    def test_scenario_list_and_picker_share_the_saved_pair_and_keep_scenario_ids(self):
        task = quick_failover.build_task(SETTINGS, ROUTES, OPTIONS)
        key = scheduler.QUICK_SETUP_FAILOVER_TASK_ID
        with patch.object(scheduler.SCHEDULER, "read", return_value={key: task}), \
                patch.object(scenario_panel, "selection", return_value=("whitelist", "blocked")), \
                patch("routing_panel.read_settings", return_value=SETTINGS), \
                patch("service_routes_panel.read_services", return_value=[]):
            page = scenario_panel.render_list(SETTINGS, [], str)
            picker = scenario_panel.render_picker()

        self.assertIn(f'href="/?tab=scheduler&amp;edit={key}"', page)
        grouped = page.split('scope="rowgroup">', 1)[1].split('</tbody>', 1)[0]
        self.assertLess(grouped.index('edit=blocked'), grouped.index('edit=whitelist'))
        self.assertIn(text("Основной сценарий"), grouped)
        self.assertIn(text("Резервный сценарий"), grouped)
        self.assertIn(f'class="scenario-active">{text("Активен")}', grouped)
        options = picker.split(f'<optgroup label="{text("Автопереключение")}">', 1)[1].split('</optgroup>', 1)[0]
        self.assertIn('value="blocked" selected', options)
        self.assertIn('value="whitelist" class="current-route"', options)
        self.assertNotIn(f'value="{key}"', picker)

    def test_pair_disappears_when_task_or_counterpart_is_missing_and_labels_disabled_tasks(self):
        task = quick_failover.build_task(SETTINGS, ROUTES, OPTIONS)
        key = scheduler.QUICK_SETUP_FAILOVER_TASK_ID
        choices = [("blocked", "Main"), ("whitelist", "Backup")]
        with patch.object(scheduler.SCHEDULER, "read", return_value={key: {**task, "enabled": False}}):
            pair = quick_failover.configured_scenario_pair()
        self.assertFalse(pair.enabled)
        self.assertIn(f'<optgroup label="{text("Автопереключение отключено")}">',
                      scenario_panel.render_scenario_options(choices, pair))
        self.assertNotIn('<optgroup', scenario_panel.render_scenario_options(choices[:1], pair))

        with patch.object(scheduler.SCHEDULER, "read", return_value={}):
            self.assertIsNone(quick_failover.configured_scenario_pair())
        task["steps"][0]["conditions"].pop()
        with patch.object(scheduler.SCHEDULER, "read", return_value={key: task}):
            self.assertIsNone(quick_failover.configured_scenario_pair())
