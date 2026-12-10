from contextlib import closing, contextmanager
import json
import sqlite3
import sys
import tempfile
import unittest
from pathlib import Path
from threading import Lock
from types import SimpleNamespace
from urllib.parse import urlencode
from unittest.mock import Mock, patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import quick_failover
import scheduler
import configuration_draft
import routing_panel
import scenario_panel
import service_routes_panel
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
    @contextmanager
    def stored_panel(self, settings=SETTINGS, services=()):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            rules = root / "rules"
            rules.mkdir()
            settings_path = rules / configuration_draft.SCENARIO_SETTINGS
            settings_path.write_text(json.dumps(settings), encoding="utf-8")
            service_path = rules / configuration_draft.SCENARIO_RULES
            service_path.write_text(json.dumps(services), encoding="utf-8")
            instance = scheduler.Scheduler()

            def write(path, raw):
                if not configuration_draft.capture_write(path, raw):
                    path.write_bytes(raw)

            with patch.object(configuration_draft, "ROOT", root), \
                    patch.object(routing_panel, "BASE", rules), \
                    patch.object(routing_panel, "SETTINGS", settings_path), \
                    patch.object(routing_panel, "available_main_routes", return_value=ROUTES), \
                    patch.object(routing_panel, "global_info", return_value={"now": PRIMARY}), \
                    patch.object(service_routes_panel, "BASE", rules), \
                    patch.object(service_routes_panel, "DATA", service_path), \
                    patch.object(scheduler, "FILE", rules / "scheduler-tasks.json"), \
                    patch.object(scheduler, "SCHEDULER", instance), \
                    patch.object(scheduler, "write", Path.write_bytes), \
                    patch("durable_io.write", write):
                yield instance, rules

    def test_apply_publishes_the_draft_scheduler_after_runtime_validation(self):
        from manage_ru_blocked import execute_queued_action

        with self.stored_panel() as (instance, _):
            data = {**OPTIONS, "enabled": "1", "name": "New failover", "action": "scenario_failover_save"}
            staged = configuration_draft.stage(urlencode(data), execute_queued_action)
            self.assertTrue(staged["pending"])
            self.assertEqual(instance.read(), {})
            with configuration_draft.preview():
                key, = instance.read()

            def apply_routes(data, report, committed, job_id, *, finalize, **kwargs):
                self.assertEqual(instance.read(), {})
                self.assertIn(key, instance.failover_pauses)
                finalize()
                self.assertEqual(instance.read()[key]["name"], "New failover")
                committed(lambda: None)

            with patch("route_batch.snapshot", return_value=[]), patch("route_batch.apply", side_effect=apply_routes):
                configuration_draft.apply(revision=staged["revision"])
            self.assertFalse(instance.failover_pauses)
            self.assertFalse(configuration_draft.status()["pending"])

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
        expected = [direct, control, reserve, ("failover_transition", {
            "route": RESERVE, "scenario": "whitelist", "source_scenario": "blocked"})]
        self.assertEqual(self.run_task("blocked", [False, True, True], change_ok=False), expected)
        self.assertEqual(self.run_task("blocked", [False, True, True]), expected)

    def test_reserve_scenario_waits_for_direct_and_primary_recovery(self):
        direct = ("check", EXTERNAL, ["DIRECT"])
        primary = ("check", EXTERNAL, [PRIMARY])
        self.assertEqual(self.run_task("custom"), [])
        self.assertEqual(self.run_task("whitelist", [False]), [direct])
        self.assertEqual(self.run_task("whitelist", [True, False]), [direct, primary])
        self.assertEqual(self.run_task("whitelist", [True, True]),
                         [direct, primary, ("failover_transition", {
                             "route": PRIMARY, "scenario": "blocked", "source_scenario": "whitelist"})])

    def test_scheduler_converts_the_original_generated_pair_without_changing_user_tasks(self):
        task = quick_failover.build_task(SETTINGS, ROUTES, OPTIONS)
        legacy = {**task, "steps": []}
        for step in task["steps"]:
            if step["template"] == "failover_transition":
                route_id = step["id"].replace("-scenario", "-route")
                legacy["steps"].append({
                    "id": route_id, "template": "channel", "inputs": {"route": step["inputs"]["route"]},
                    "conditions": [{"output": "success", "op": "eq", "value": True, "next": step["id"]}],
                    "next": "",
                })
                legacy["steps"].append({**step, "template": "scenario",
                                        "inputs": {"scenario": step["inputs"]["scenario"]}})
            else:
                branches = [{**rule, "next": rule["next"].replace("-scenario", "-route")}
                            for rule in step["conditions"]]
                legacy["steps"].append({**step, "conditions": branches})
        group = scheduler.QUICK_SETUP_FAILOVER_TASK_ID
        with self.stored_panel() as (fixture, _):
            fixture._write({group: legacy, "regular": legacy})
            saved = fixture.read()
            options = quick_failover.group_options(group)
        self.assertEqual(saved[group]["steps"], task["steps"])
        self.assertEqual(saved["regular"]["steps"], legacy["steps"])
        self.assertEqual((options["primary_route"], options["reserve_route"]), (PRIMARY, RESERVE))

    def test_paired_transition_stages_both_changes_and_keeps_old_settings_on_failure(self):
        from task_templates import apply_scenario

        with self.stored_panel():
            def reject(_report, _after, _job, revision, *, discard_on_failure, finalize):
                self.assertTrue(discard_on_failure)
                self.assertEqual(configuration_draft.status()["revision"], revision)
                with configuration_draft.preview():
                    staged = routing_panel.read_settings()
                self.assertEqual((staged["quick_scenario"], staged["main_proxy"]), ("all", RESERVE))
                active = routing_panel.read_settings()
                self.assertEqual((active["quick_scenario"], active["main_proxy"]), ("blocked", PRIMARY))
                raise RuntimeError("reload failed")

            before_apply = Mock()
            with (patch.object(configuration_draft, "apply", side_effect=reject),
                  patch.object(routing_panel, "set_global_proxy") as live_route,
                  self.assertRaisesRegex(RuntimeError, "reload failed")):
                apply_scenario("all", Mock(), job_id=1, before_apply=before_apply, after_commit=Mock(),
                               route=RESERVE, source_scenario="blocked")
            before_apply.assert_called_once_with()
            live_route.assert_not_called()
            self.assertFalse(configuration_draft.status()["pending"])

    def test_rejects_stale_configuration_and_unknown_reserve(self):
        for change in ({"primary_route": RESERVE}, {"reserve_route": "CHANNEL-missing"},
                       {"reserve_scenario": "blocked"}, {"address": "invalid"}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                quick_failover.build_task(SETTINGS, ROUTES, {**OPTIONS, **change})

    def test_existing_group_preserves_a_route_that_is_no_longer_available(self):
        previous = quick_failover.build_task(SETTINGS, ROUTES, OPTIONS)
        current_routes = [PRIMARY, "DIRECT"]
        updated = quick_failover.build_task(SETTINGS, current_routes, OPTIONS, previous=previous)
        self.assertEqual(updated["steps"], previous["steps"])
        with self.assertRaises(ValueError):
            quick_failover.build_task(SETTINGS, current_routes, {**OPTIONS, "reserve_route": "CHANNEL-other"},
                                      previous=previous)

    def test_apply_registers_only_after_success_and_updates_one_existing_task(self):
        with self.stored_panel() as (fixture, rules), \
                patch("quick_scenarios.prepare_blocked"), patch("configuration_draft.apply") as apply, \
                closing(sqlite3.connect(rules / "configuration-jobs.sqlite3")) as database:
            database.execute("CREATE TABLE jobs (id INTEGER PRIMARY KEY, status TEXT)")
            database.commit()

            def finish_job(job_id, status):
                database.execute("INSERT OR REPLACE INTO jobs VALUES (?, ?)", (job_id, status))
                database.commit()

            def complete(_report, _after_commit, job_id, revision, *, finalize=None):
                manifest = configuration_draft.load()
                self.assertEqual(manifest["revision"], revision)
                for name, entry in manifest["files"].items():
                    shadow = configuration_draft.directory() / entry["file"]
                    (rules / name).write_bytes(shadow.read_bytes())
                finalize()
                finish_job(job_id, "done")
                configuration_draft.load()
                return "Применено."

            fixture.initialize_vpn_health(EXTERNAL)
            apply.side_effect = ValueError("Конфигурация отклонена")
            with self.assertRaisesRegex(ValueError, "Конфигурация отклонена"):
                quick_failover.apply_configuration(OPTIONS, lambda _: None, None, 1, 0)
            self.assertEqual(set(fixture.read()), {scheduler.VPN_HEALTH_TASK_ID})
            finish_job(1, "failed")
            self.assertFalse(configuration_draft.status()["pending"])
            self.assertNotIn("scenario_profiles", routing_panel.read_settings())

            apply.side_effect = complete
            for job_id, interval in enumerate((120, 60, 60), 2):
                current = routing_panel.read_settings()["quick_scenario"]
                revision = configuration_draft.status()["revision"]
                options = {**OPTIONS, "primary_scenario": current, "interval": interval}
                quick_failover.apply_configuration(options, lambda _: None, None, job_id, revision)
            tasks = fixture.read()
            key = scheduler.QUICK_SETUP_FAILOVER_TASK_ID
            self.assertEqual(set(tasks), {key, scheduler.VPN_HEALTH_TASK_ID})
            self.assertEqual(tasks[key]["interval"], 60)
            self.assertEqual(tasks[key]["revision"], 2)
            pair = quick_failover.scenario_pair(tasks[key], task_id=key)
            self.assertTrue(pair.owned)
            self.assertEqual(tasks[key]["failover_sources"], {"primary": "blocked", "reserve": "whitelist"})
            current = routing_panel.read_settings()
            self.assertEqual(current["quick_scenario"], pair.primary)
            self.assertEqual(set(current["scenario_profiles"]), {pair.primary, pair.reserve})

            apply.side_effect = None
            apply.return_value = "Применено."
            quick_failover.apply_configuration({"enabled": False}, lambda _: None, None, 5,
                                               configuration_draft.status()["revision"])
            self.assertEqual(fixture.read(), tasks)

    def test_named_groups_get_independent_copies_and_preserve_pending_draft(self):
        source = {"name": "Office original", "fallback": "DIRECT"}
        settings = {**SETTINGS, "scenario_profiles": {"blocked": source}}
        rule = {"id": "source-rule", "name": "Office rule", "quick_scenario": "blocked",
                "target": "DIRECT", "domains": ["example.test"], "scenario_custom": True}
        with self.stored_panel(settings, [rule]) as (fixture, _):
            configuration_draft.stage("action=routing_save", lambda _: routing_panel.write_settings(
                {**routing_panel.read_settings(), "main_proxy": RESERVE}))
            for name in ("Office switching", "Lab switching"):
                quick_failover.save_group("", {**OPTIONS, "name": name})

            groups = fixture.snapshot()["scenario_pairs"]
            self.assertEqual({pair["name"] for pair in groups}, {"Office switching", "Lab switching"})
            self.assertEqual(len(fixture.read()), 2)
            self.assertTrue(all(pair["owned"] for pair in groups))
            primary_copies = {pair["primary"] for pair in groups}
            copies = primary_copies | {pair["reserve"] for pair in groups}
            self.assertEqual(len(copies), 4)
            active = routing_panel.read_settings()
            self.assertEqual(active["quick_scenario"], "blocked")
            self.assertEqual(active["main_proxy"], PRIMARY)
            self.assertEqual(active["scenario_profiles"]["blocked"], source)
            self.assertEqual(set(active["scenario_profiles"]), {"blocked", *copies})
            for key in primary_copies:
                self.assertEqual(active["scenario_profiles"][key], {**source, "base": "blocked"})
            saved_rules = service_routes_panel.read_services(normalize=False)
            self.assertEqual(saved_rules[0], rule)
            self.assertEqual({item["quick_scenario"] for item in saved_rules[1:]}, primary_copies)
            self.assertEqual(len({item["id"] for item in saved_rules}), 3)
            self.assertTrue(configuration_draft.status()["pending"])
            with configuration_draft.preview():
                self.assertEqual(routing_panel.read_settings()["main_proxy"], RESERVE)
                self.assertEqual(set(routing_panel.read_settings()["scenario_profiles"]), {"blocked", *copies})

    def test_select_group_stages_route_and_primary_without_changing_live_state(self):
        from manage_ru_blocked import execute_queued_action

        with self.stored_panel({**SETTINGS, "main_proxy": "DIRECT"}) as (fixture, _):
            quick_failover.save_group("", {**OPTIONS, "name": "Office", "primary_scenario": "all"})
            pair, = quick_failover.configured_scenario_pairs()
            before = fixture.read()
            value = quick_failover.FAILOVER_CHOICE_PREFIX + pair.task_id
            payload = {"body": urlencode({"action": "quick_scenario", "scenario": value})}
            with patch.object(routing_panel, "set_global_proxy") as apply_route:
                execute_queued_action(payload)
                apply_route.assert_not_called()
            self.assertEqual(routing_panel.read_settings()["main_proxy"], "DIRECT")
            self.assertEqual(routing_panel.read_settings()["quick_scenario"], "blocked")
            with configuration_draft.preview():
                staged = routing_panel.read_settings()
                self.assertEqual((staged["quick_scenario"], staged["main_proxy"]), (pair.primary, PRIMARY))
            self.assertEqual(fixture.read(), before)

            old = before[pair.task_id]
            fixture.change({"action": "set_enabled", "id": pair.task_id, "enabled": False, "revision": old["revision"]})
            self.assertIn("уже выбрана", execute_queued_action(payload))
            self.assertFalse(fixture.read()[pair.task_id]["enabled"])
            configuration_draft.discard()
            with self.assertRaisesRegex(ValueError, "отключена"):
                execute_queued_action(payload)
            self.assertFalse(configuration_draft.status()["pending"])

    def test_delete_group_removes_its_copies_rules_and_job_but_keeps_other_draft_edits(self):
        from manage_ru_blocked import execute_queued_action

        source = {"id": "source-rule", "name": "Office", "quick_scenario": "blocked",
                  "target": "DIRECT", "domains": ["example.test"], "scenario_custom": True}
        with self.stored_panel(SETTINGS, [source]) as (fixture, _):
            quick_failover.save_group("", {**OPTIONS, "name": "Office", "enabled": False})
            pair, = quick_failover.configured_scenario_pairs()
            configuration_draft.stage("action=routing_save", lambda _: routing_panel.write_settings(
                {**routing_panel.read_settings(), "main_proxy": RESERVE}))
            raw = urlencode({"action": "scenario_failover_delete", "task_id": pair.task_id})

            with self.assertRaisesRegex(ValueError, "Подтвердите удаление"):
                configuration_draft.stage(raw, execute_queued_action)
            with self.assertRaisesRegex(ValueError, "группу целиком"):
                scenario_panel.delete_scenario(pair.primary, routing_panel.read_settings())
            raw += "&" + urlencode({"confirm_task_id": pair.task_id})

            other_task = fixture.change({"action": "save", "task": {
                "name": "Other task", "enabled": True, "interval": 120,
                "steps": [{"template": "scenario", "id": "switch", "inputs": {"scenario": pair.primary}}],
            }})
            with self.assertRaisesRegex(ValueError, "Other task"):
                configuration_draft.stage(raw, execute_queued_action)
            self.assertIn(pair.task_id, fixture.read())
            fixture.change({"action": "delete", "id": other_task, "revision": 1})

            fixture.manual.add(pair.task_id)
            fixture.latest[pair.task_id] = {}
            before = fixture.read()
            result = configuration_draft.stage(raw, execute_queued_action)
            self.assertEqual(result["message"], "Удаление автопереключения сохранено в черновик.")
            self.assertTrue(result["pending"])
            self.assertIn(pair.task_id, fixture.manual)
            self.assertIn(pair.task_id, fixture.latest)
            self.assertEqual(fixture.read(), before)
            saved = routing_panel.read_settings()
            self.assertEqual((saved["main_proxy"], saved["quick_scenario"]), (PRIMARY, "blocked"))
            self.assertIn(pair.primary, saved["scenario_profiles"])
            with configuration_draft.preview():
                self.assertEqual(fixture.read(), {})
                staged = routing_panel.read_settings()
                self.assertEqual(staged["main_proxy"], RESERVE)
                self.assertNotIn("scenario_profiles", staged)
                self.assertEqual(service_routes_panel.read_services(normalize=False), [source])

    def test_group_json_stages_full_task_and_keeps_advanced_steps_when_editing_fields(self):
        from manage_ru_blocked import execute_queued_action

        with self.stored_panel() as (fixture, _):
            quick_failover.save_group("", {**OPTIONS, "name": "Office"})
            pair, = quick_failover.configured_scenario_pairs()
            before = fixture.read()[pair.task_id]
            document = {"task_id": pair.task_id, **json.loads(json.dumps(before))}
            document.update(name="Office backup", enabled=False)
            check = next(step for step in document["steps"] if step["id"] == "local-control")
            check["inputs"]["max_parallel"] += 1
            body = urlencode({"action": "scenario_failover_json_save", "task_id": pair.task_id,
                              "scenario_json": json.dumps(document)})
            result = configuration_draft.stage(body, execute_queued_action)
            self.assertTrue(result["pending"])
            self.assertEqual(fixture.read()[pair.task_id], before)
            with self.assertRaisesRegex(ValueError, "уже изменена"):
                configuration_draft.stage(body, execute_queued_action)
            with configuration_draft.preview():
                preview = fixture.read()[pair.task_id]
                self.assertFalse(preview["enabled"])
                self.assertEqual(preview["name"], "Office backup")
                self.assertEqual(preview["steps"], document["steps"])
                values = quick_failover.group_options(pair.task_id)

            fields = urlencode({**values, "name": "Office test", "enabled": "0", "interval": 240,
                                "action": "scenario_failover_save", "task_id": pair.task_id})
            configuration_draft.stage(fields, execute_queued_action)
            with configuration_draft.preview():
                preview = fixture.read()[pair.task_id]
                self.assertEqual(preview["name"], "Office test")
                self.assertEqual(preview["interval"], 240)
                self.assertEqual(preview["steps"], document["steps"])
            configuration_draft.discard()
            self.assertEqual(fixture.read()[pair.task_id], before)

    def test_group_json_creation_can_be_removed_before_apply(self):
        from manage_ru_blocked import execute_queued_action

        with self.stored_panel() as (fixture, _):
            fixture._write({})
            document = {**quick_failover.new_group_document(), **OPTIONS, "name": "Draft copy"}
            body = urlencode({"action": "scenario_failover_json_save", "scenario_json": json.dumps(document)})
            configuration_draft.stage(body, execute_queued_action)
            self.assertEqual(fixture.read(), {})
            self.assertNotIn("scenario_profiles", routing_panel.read_settings())
            with configuration_draft.preview():
                pair, = quick_failover.configured_scenario_pairs()
                self.assertEqual(set(routing_panel.read_settings()["scenario_profiles"]), {pair.primary, pair.reserve})
            delete = urlencode({"action": "scenario_failover_delete", "task_id": pair.task_id,
                                "confirm_task_id": pair.task_id})
            configuration_draft.stage(delete, execute_queued_action)
            with configuration_draft.preview():
                self.assertEqual(quick_failover.configured_scenario_pairs(), ())
                self.assertNotIn("scenario_profiles", routing_panel.read_settings())

    def test_group_json_keeps_legacy_group_members_and_stages_owned_copies(self):
        from manage_ru_blocked import execute_queued_action

        with self.stored_panel() as (fixture, _):
            task_id = scheduler.QUICK_SETUP_FAILOVER_TASK_ID
            task = quick_failover.build_task(SETTINGS, ROUTES, OPTIONS)
            fixture._write({task_id: task})
            document = {"task_id": task_id, "revision": 0, **task}

            def save_document():
                body = urlencode({"action": "scenario_failover_json_save", "task_id": task_id,
                                  "scenario_json": json.dumps(document)})
                return configuration_draft.stage(body, execute_queued_action)

            document["owner_scenario"] = "all"
            with self.assertRaisesRegex(ValueError, "Идентификаторы сценариев"):
                save_document()
            self.assertFalse(configuration_draft.status()["pending"])
            document["owner_scenario"] = task["owner_scenario"]
            save_document()
            self.assertFalse(quick_failover.scenario_pair(fixture.read()[task_id]).owned)
            with configuration_draft.preview():
                staged = fixture.read()[task_id]
                pair = quick_failover.scenario_pair(staged)
                self.assertTrue(pair.owned)
                self.assertEqual(staged["failover_sources"], {"primary": "blocked", "reserve": "whitelist"})
                self.assertEqual(staged["owner_scenario"], pair.primary)
                current = routing_panel.read_settings()
                self.assertEqual(set(current["scenario_profiles"]), {pair.primary, pair.reserve})

    def test_delete_group_refuses_active_copy_and_preserves_legacy_originals(self):
        group_id = scheduler.QUICK_SETUP_FAILOVER_TASK_ID
        with self.stored_panel(SETTINGS) as (fixture, rules):
            fixture._write({group_id: quick_failover.build_task(SETTINGS, ROUTES, OPTIONS)})
            quick_failover.delete_group(group_id)
            self.assertEqual(routing_panel.read_settings()["quick_scenario"], "blocked")
            self.assertFalse(fixture.read())
            quick_failover.save_group("", {**OPTIONS, "name": "Office"})
            pair, = quick_failover.configured_scenario_pairs()
            saved = routing_panel.read_settings()
            (rules / configuration_draft.SCENARIO_SETTINGS).write_text(
                json.dumps({**saved, "quick_scenario": pair.reserve}), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "выберите другой сценарий"):
                quick_failover.delete_group(pair.task_id)
            self.assertIn(pair.task_id, fixture.read())
            self.assertIn(pair.reserve, routing_panel.read_settings()["scenario_profiles"])

    def test_select_group_reuses_the_live_reserve_when_draft_points_outside_group(self):
        from manage_ru_blocked import execute_queued_action

        def choose(value):
            return execute_queued_action({"body": urlencode({"action": "quick_scenario", "scenario": value})})

        with self.stored_panel() as (_, rules):
            quick_failover.save_group("", {**OPTIONS, "name": "Office", "reserve_scenario": "custom"})
            pair, = quick_failover.configured_scenario_pairs()
            applied = {**routing_panel.read_settings(), "quick_scenario": pair.reserve, "main_proxy": RESERVE}
            (rules / configuration_draft.SCENARIO_SETTINGS).write_text(json.dumps(applied), encoding="utf-8")
            choose("all")
            configuration_draft.stage("action=routing_save", lambda _: routing_panel.write_settings(
                {**routing_panel.read_settings(), "main_proxy": PRIMARY}))
            with configuration_draft.preview():
                draft = routing_panel.read_settings()
                self.assertEqual((draft["quick_scenario"], draft["main_proxy"]), ("all", PRIMARY))
            choose(quick_failover.FAILOVER_CHOICE_PREFIX + pair.task_id)
            with configuration_draft.preview():
                draft = routing_panel.read_settings()
                self.assertEqual((draft["quick_scenario"], draft["main_proxy"]), (pair.reserve, RESERVE))

    def test_select_group_repairs_the_chosen_members_route_only_when_enabled(self):
        from manage_ru_blocked import execute_queued_action

        with self.stored_panel() as (fixture, rules):
            quick_failover.save_group("", {**OPTIONS, "name": "Office", "reserve_scenario": "custom"})
            pair, = quick_failover.configured_scenario_pairs()
            applied = {**routing_panel.read_settings(), "quick_scenario": pair.reserve, "main_proxy": PRIMARY}
            (rules / configuration_draft.SCENARIO_SETTINGS).write_text(json.dumps(applied), encoding="utf-8")
            value = quick_failover.FAILOVER_CHOICE_PREFIX + pair.task_id
            payload = {"body": urlencode({"action": "quick_scenario", "scenario": value})}
            execute_queued_action(payload)
            self.assertEqual(routing_panel.read_settings()["main_proxy"], PRIMARY)
            with configuration_draft.preview():
                draft = routing_panel.read_settings()
                self.assertEqual((draft["quick_scenario"], draft["main_proxy"]), (pair.reserve, RESERVE))

            configuration_draft.discard()
            task = fixture.read()[pair.task_id]
            fixture.change({"action": "set_enabled", "id": pair.task_id, "enabled": False, "revision": task["revision"]})
            execute_queued_action(payload)
            self.assertFalse(configuration_draft.status()["pending"])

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

    def test_scenario_list_keeps_legacy_scenarios_as_ordinary_choices(self):
        task = quick_failover.build_task(SETTINGS, ROUTES, OPTIONS)
        key = scheduler.QUICK_SETUP_FAILOVER_TASK_ID
        with patch.object(scheduler.SCHEDULER, "read", return_value={key: task}), \
                patch.object(scenario_panel, "selection", return_value=("whitelist", "blocked")), \
                patch("routing_panel.read_settings", return_value=SETTINGS), \
                patch("service_routes_panel.read_services", return_value=[]):
            page = scenario_panel.render_list(SETTINGS, [], str)
            picker = scenario_panel.render_picker()

        self.assertIn(f'href="/?tab=scenarios&amp;edit=failover-{key}"', page)
        self.assertNotIn('href="/?tab=scheduler', page)
        footer = page.split('</table><div class="scenario-new-actions">', 1)[1]
        self.assertIn('class="action-button" href="/?tab=scenarios&amp;edit=new"', footer)
        self.assertIn('class="action-button" href="/?tab=scenarios&amp;edit=failover-new"', footer)
        grouped = page.split(f'id="scenario-pair-{key}"', 1)[1].split('</tbody>', 1)[0]
        self.assertIn(text("Откройте редактирование и сохраните группу, чтобы создать копии сценариев."), grouped)
        self.assertNotIn('edit=blocked', grouped)
        self.assertNotIn('edit=whitelist', grouped)
        self.assertEqual(page.count('edit=blocked'), 1)
        self.assertEqual(page.count('edit=whitelist'), 1)
        self.assertNotIn('<optgroup', picker)
        self.assertIn('value="blocked" selected', picker)
        self.assertIn('value="whitelist" class="current-route"', picker)
        self.assertNotIn(f'value="{key}"', picker)

    def test_scenario_picker_labels_owned_copies_and_preserves_their_ids(self):
        pair = SimpleNamespace(primary="scenario-7", reserve="scenario-8", owned=True, name="Office & lab")
        choices = [("blocked", "Original"), ("scenario-7", "Primary copy"), ("scenario-8", "Reserve copy")]
        options = scenario_panel.render_scenario_options(choices, (pair,), active="scenario-8", selected="scenario-7")
        ordinary, group = options.split('<optgroup label="Office &amp; lab">', 1)
        self.assertIn('value="blocked"', ordinary)
        self.assertNotIn('value="scenario-7"', ordinary)
        self.assertIn('value="scenario-7" selected', group)
        self.assertIn('value="scenario-8" class="current-route"', group)
        self.assertNotIn('<optgroup', scenario_panel.render_scenario_options(choices[:2], (pair,)))

    def test_dashboard_picker_selects_the_group_for_either_member(self):
        pair = quick_failover.ScenarioPair("scenario-7", "scenario-8", True, "quick-setup-failover", "Office & lab", True)
        settings = {**SETTINGS, "scenario_profiles": {
            "scenario-7": {"name": "Primary copy"}, "scenario-8": {"name": "Reserve copy"},
        }}
        with patch.object(scenario_panel, "configured_scenario_pairs", return_value=(pair,)), \
                patch("routing_panel.read_settings", return_value=settings), \
                patch("service_routes_panel.read_services", return_value=[]):
            for selection in ((pair.primary, pair.reserve), (pair.reserve, pair.primary)):
                with patch.object(scenario_panel, "selection", return_value=selection):
                    picker = scenario_panel.render_picker()
                self.assertIn('value="failover:quick-setup-failover" selected class="current-route">Office &amp; lab', picker)
                self.assertIn('value="blocked"', picker)
                for internal in ('value="scenario-7"', 'value="scenario-8"', '<optgroup'):
                    self.assertNotIn(internal, picker)
            with patch.object(scenario_panel, "configured_scenario_pairs", return_value=(pair._replace(enabled=False),)), \
                    patch.object(scenario_panel, "selection", return_value=("blocked", "blocked")):
                picker = scenario_panel.render_picker()
            self.assertIn('value="failover:quick-setup-failover" disabled>Office &amp; lab', picker)

    def test_pairs_omit_missing_or_incomplete_tasks_and_include_disabled_tasks(self):
        task = quick_failover.build_task(SETTINGS, ROUTES, OPTIONS)
        key = scheduler.QUICK_SETUP_FAILOVER_TASK_ID
        with patch.object(scheduler.SCHEDULER, "read", return_value={key: {**task, "enabled": False}}):
            pair, = quick_failover.configured_scenario_pairs()
        self.assertFalse(pair.enabled)

        with patch.object(scheduler.SCHEDULER, "read", return_value={}):
            self.assertFalse(quick_failover.configured_scenario_pairs())
        task["steps"][0]["conditions"].pop()
        with patch.object(scheduler.SCHEDULER, "read", return_value={key: task}):
            self.assertFalse(quick_failover.configured_scenario_pairs())
