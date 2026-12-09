import importlib.util
import json
import sys
import tempfile
import unittest
from html import escape
from pathlib import Path
from urllib.parse import parse_qs, urlencode
from unittest.mock import Mock, patch


PACKAGE = Path(__file__).resolve().parents[1] / "vendor" / "panel"
sys.path.insert(0, str(PACKAGE / "panel"))
import configuration_draft
import geodata_panel
import geodata_search
import network_priority
import quick_scenarios
import routing_panel
import scenario_panel
import service_routes_panel
from ui_i18n import LANGUAGE

spec = importlib.util.spec_from_file_location("scenario_dns_test", PACKAGE / "panel" / "dns_panel.py")
dns_panel = importlib.util.module_from_spec(spec)
spec.loader.exec_module(dns_panel)


class ScenarioProfilesTests(unittest.TestCase):
    def test_scenario_list_includes_editable_subscription_profiles_with_status(self):
        provider = {"proxies": {}, "default_target": "DIRECT", "rules": []}

        def node(name, subscription, label, *, title=None):
            value = {"proxy": {"name": name}, "subscription": subscription, "source_label": label,
                     "provider_profile_key": name, "provider_profile": provider, "balance": True}
            if title is not None:
                value["provider_scenario"] = {"name": title}
            return value

        db = {
            "subscriptions": {
                "main": {"name": 'VPN & "Plus"', "provider_profiles": [{"name": "Metadata without an editor"}]},
                "paused": {"name": "Paused VPN", "balance_paused": True},
            },
            "nodes": [
                node("main & proxy", "main", "Original label", title="Edited <scenario>"),
                node("reserve-proxy", "main", "Reserve profile"),
                node("paused-proxy", "paused", "Paused profile"),
                node("idle-proxy", "main", "Idle profile"),
                {"proxy": {"name": "Shared connection without a scenario"}, "subscription": "main"},
            ],
        }
        draft = {"main_proxy": "CHANNEL-reserve-proxy", "quick_scenario": "all",
                 "subscription_scenario": "subscription:reserve-proxy"}
        applied = {"main_proxy": "CHANNEL-main-proxy", "quick_scenario": "all",
                   "subscription_scenario": "subscription:main & proxy"}
        token = LANGUAGE.set("ru")
        try:
            with patch.object(configuration_draft, "active_bytes", return_value=json.dumps(applied).encode()):
                page = scenario_panel.render_list(draft, [], str, pairs=(), db=db)
        finally:
            LANGUAGE.reset(token)

        def profile_row(name):
            query = urlencode({"tab": "vpn", "profile_scenario": name, "scenario_embed": 1, "return_tab": "scenarios"})
            href = 'href="/?' + escape(query) + '"'
            row = next(item for item in page.split("</tr>") if href in item)
            self.assertIn("data-scenario-editor", row)
            return row

        main = profile_row("main & proxy")
        self.assertIn("Edited &lt;scenario&gt;", main)
        self.assertIn("Подписка · VPN &amp; &quot;Plus&quot;", main)
        self.assertIn(">Основной</span>", main)
        reserve = profile_row("reserve-proxy")
        self.assertIn("Reserve profile", reserve)
        self.assertIn("Выбран в черновике", reserve)
        self.assertEqual(page.count('class="scenario-active"'), 1)
        self.assertIn("Отключено", profile_row("paused-proxy"))
        idle = profile_row("idle-proxy")
        for status in ("Основной", "Выбран в черновике", "Отключено"):
            self.assertNotIn(status, idle)
        self.assertIn('href="/?tab=scenarios&amp;edit=all"', page)
        self.assertNotIn("Metadata without an editor", page)
        self.assertNotIn("Shared connection without a scenario", page)

    def test_scenario_picker_can_choose_ordinary_or_subscription_for_the_same_route(self):
        normal = {"main_proxy": "CHANNEL-Plan-VPN", "quick_scenario": "blocked"}
        active = {**normal, "subscription_scenario": "subscription:Plan VPN"}
        node = {"proxy": {"name": "Plan VPN"}, "provider_profile": {"rules": []},
                "provider_scenario": {"name": "Edited plan & rules"}}
        with patch.object(configuration_draft, "active_bytes", return_value=json.dumps(active).encode()), \
                patch.object(routing_panel, "read_settings", side_effect=[active, normal, {**normal, "main_proxy": "LOADBALANCE"}]), \
                patch.object(service_routes_panel, "read_services", return_value=[]), \
                patch.object(scenario_panel, "configured_scenario_pairs", return_value=()), \
                patch("proxy_manager.read", return_value={"nodes": [node]}):
            linked = scenario_panel.render_picker()
            restored = scenario_panel.render_picker()
            other_route = scenario_panel.render_picker()

        option = 'value="subscription:Plan VPN" data-profile-route="CHANNEL-Plan-VPN"'
        self.assertIn('data-normal-scenario="blocked">', linked)
        self.assertIn(option + ' selected class="current-route">Edited plan &amp; rules', linked)
        self.assertNotIn('value="blocked" selected', linked)
        self.assertIn('data-normal-scenario="blocked">', restored)
        self.assertIn(option + ' class="current-route"', restored)
        self.assertIn(option + ' hidden disabled', other_route)
        self.assertIn('value="blocked" selected', restored)

    def test_scenario_delete_is_disabled_for_each_builtin(self):
        for key in ("all", "blocked", "outside-ru", "whitelist"):
            with self.subTest(key=key):
                header = scenario_panel.scenario_header({}, key)
                self.assertIn('class="danger" disabled', header)
                self.assertNotIn('id="scenario-delete-form"', header)

    def test_scenario_editor_hides_delete_for_failover_member(self):
        settings = {"scenario_profiles": {"scenario-1": {"base": "custom", "name": "Primary copy"}}}
        header = scenario_panel.scenario_header(settings, "scenario-1", part_of_failover=True)

        self.assertNotIn("data-scenario-delete-open", header)
        self.assertNotIn('id="scenario-delete-form"', header)
        self.assertIn('name="action" value="scenario_save"', header)

    def test_scenario_list_offers_deletion_for_standalone_scenarios_and_whole_pairs(self):
        from quick_failover import ScenarioPair

        settings = {"quick_scenario": "blocked", "scenario_profiles": {
            "scenario-1": {"base": "custom", "name": 'Manual <VPN> & "test"'},
            "scenario-2": {"base": "blocked"},
            "scenario-3": {"base": "whitelist"},
        }}
        pairs = (ScenarioPair("scenario-2", "scenario-3", False, "failover", "Auto", owned=True),)
        with patch.object(configuration_draft, "active_bytes", return_value=json.dumps(settings).encode()):
            page = scenario_panel.render_list(settings, [], str, pairs=pairs)

        self.assertEqual(page.count("data-scenario-delete-open="), 2)
        self.assertIn('data-scenario-delete-open="scenario-1"', page)
        self.assertIn('data-scenario-delete-name="Manual &lt;VPN&gt; &amp; &quot;test&quot;"', page)
        self.assertEqual(page.count('id="scenario-delete-dialog"'), 1)
        self.assertIn('name="action" value="scenario_delete"', page)
        self.assertNotIn('data-scenario-delete-open="scenario-2"', page)
        self.assertNotIn('data-scenario-delete-open="scenario-3"', page)
        self.assertIn('data-scenario-delete-open="failover" data-scenario-delete-name="Auto"'
                      ' data-scenario-delete-failover="owned"', page)

    def test_scenario_delete_checks_scheduler_and_keeps_other_settings(self):
        import geodata_service_files
        import scheduler
        from manage_ru_blocked import execute_queued_action

        active = {"main_proxy": "DIRECT", "quick_scenario": "scenario-1", "scenario_profiles": {
            "scenario-1": {"base": "custom", "name": "Active"},
            "scenario-2": {"base": "custom", "name": "Delete candidate"},
        }}
        kept = {"id": "shared", "name": "Shared rule"}
        removed = {"id": "owned", "name": "Scoped rule", "quick_scenario": "scenario-2",
                   "geo_sets": ["GEO-" + "0" * 32 + "-ip"]}
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            rules = root / "rules"
            rules.mkdir()
            settings_path = rules / "routing-settings.json"
            settings_path.write_text(json.dumps(active), encoding="utf-8")
            service_path = rules / "service-routes.json"
            service_path.write_text(json.dumps([kept, removed]), encoding="utf-8")
            instance = scheduler.Scheduler()
            with patch.object(configuration_draft, "ROOT", root), \
                    patch.object(routing_panel, "BASE", rules), \
                    patch.object(routing_panel, "SETTINGS", settings_path), \
                    patch.object(service_routes_panel, "BASE", rules), \
                    patch.object(service_routes_panel, "DATA", service_path), \
                    patch.object(geodata_service_files, "ROOT", root), \
                    patch.object(scheduler, "FILE", rules / "tasks.json"), \
                    patch.object(scheduler, "SCHEDULER", instance), \
                    patch.object(scheduler, "write", Path.write_bytes), \
                    patch("durable_io.write", side_effect=lambda path, data: Path(path).write_bytes(data)):
                provider = geodata_service_files.provider_file(removed["geo_sets"][0])[0]
                provider.parent.mkdir(parents=True, exist_ok=True)
                provider.write_bytes(b"provider")

                def task(name, enabled, *, target="scenario-2", owner=None):
                    definition = {
                        "name": name, "enabled": enabled, "interval": 120,
                        "steps": [{"id": "switch", "template": "scenario", "inputs": {"scenario": target}}],
                    }
                    if owner:
                        definition["owner_scenario"] = owner
                    return instance.change({"action": "save", "task": definition})

                def delete(key):
                    return configuration_draft.stage(
                        urlencode({"action": "scenario_delete", "scenario": key, "confirm_scenario": key}),
                        execute_queued_action)

                with self.assertRaisesRegex(RuntimeError, "Подтвердите удаление"):
                    configuration_draft.stage("action=scenario_delete&scenario=scenario-2", execute_queued_action)

                enabled = task("Scheduled", True)
                queued = task("Queued once", False)
                task("Disabled only", False)
                owned = task("Created from scenario", True, target="blocked", owner="scenario-2")
                edited = instance.read()[owned]
                edited.pop("owner_scenario")
                instance.change({"action": "save", "id": owned, "revision": 1, "task": edited})
                self.assertEqual(instance.read()[owned]["owner_scenario"], "scenario-2")
                instance.change({"action": "run", "id": queued})
                instance.running, instance.running_task = "executing", {
                    "name": "Executing", "steps": [{"template": "scenario", "inputs": {"scenario": "scenario-2"}}]}
                marker = LANGUAGE.set("ru")
                try:
                    section = scenario_panel.render_tasks("scenario-2")
                    target_section = scenario_panel.render_tasks("blocked")
                finally:
                    LANGUAGE.reset(marker)
                self.assertIn(f'tab=scheduler&amp;edit={owned}', section)
                self.assertIn('tab=scheduler&amp;create_scenario=scenario-2', section)
                for external in ("Scheduled", "Disabled only", "Queued once", "Executing"):
                    self.assertNotIn(external, section)
                self.assertIn("Включено", section)
                self.assertNotIn("Created from scenario", target_section)
                with self.assertRaises(RuntimeError) as refusal:
                    delete("scenario-2")
                for name in ("Scheduled", "Queued once", "Executing", "Created from scenario"):
                    self.assertIn("• «" + name + "»", str(refusal.exception))
                self.assertNotIn("Disabled only", str(refusal.exception))
                self.assertFalse(configuration_draft.status()["pending"])
                self.assertTrue(provider.exists())
                with self.assertRaisesRegex(RuntimeError, "Базовый сценарий"):
                    delete("blocked")
                with self.assertRaisesRegex(RuntimeError, "Сначала выберите другой сценарий"):
                    delete("scenario-1")

                instance.change({"action": "set_enabled", "id": enabled, "revision": 1, "enabled": False})
                instance.change({"action": "set_enabled", "id": owned, "revision": 2, "enabled": False})
                instance.manual.clear()
                instance.running, instance.running_task = None, None
                configuration_draft.stage("action=routing_save", lambda _: routing_panel.write_settings(
                    {**routing_panel.read_settings(), "main_proxy": "LOADBALANCE"}))
                result = delete("scenario-2")
                self.assertEqual(result["sections"], ["routing-settings.json"])
                self.assertEqual(result["message"], "Сценарий удалён.")
                self.assertFalse(provider.exists())
                self.assertEqual([row["id"] for row in service_routes_panel.read_services()], ["shared"])
                with configuration_draft.preview():
                    self.assertEqual(routing_panel.read_settings()["main_proxy"], "LOADBALANCE")
                    self.assertNotIn("scenario-2", routing_panel.read_settings()["scenario_profiles"])
                configuration_draft.discard()
                saved = routing_panel.read_settings()
                self.assertEqual(saved["quick_scenario"], "scenario-1")
                self.assertEqual(saved["main_proxy"], "DIRECT")
                self.assertEqual(set(saved["scenario_profiles"]), {"scenario-1"})
                self.assertEqual(scenario_panel.next_scenario_key(saved), "scenario-3")
                with self.assertRaisesRegex(ValueError, "Сценарий задачи не найден"):
                    instance.change({"action": "run", "id": queued})
                with self.assertRaisesRegex(ValueError, "Сценарий задачи не найден"):
                    instance.change({"action": "set_enabled", "id": enabled, "revision": 2, "enabled": True})

    def test_scenario_default_uses_main_route_for_legacy_pinned_vpn(self):
        template = (PACKAGE / "default-config.yaml").read_text(encoding="utf-8")
        for pinned in ("LOADBALANCE", "BAL-example", "CHANNEL-example"):
            settings = {"quick_scenario": "blocked", "main_proxy": "CHANNEL-other",
                        "scenario_profiles": {"blocked": {"fallback": pinned}}}
            self.assertEqual(quick_scenarios.fallback_target(settings, "blocked"), "SELECTOR")
            runtime = quick_scenarios.compose(template, settings)
            self.assertIn("  - MATCH,SELECTOR\n  # END QUICK SCENARIO", runtime)
            self.assertNotIn("MATCH," + pinned, runtime)
        self.assertEqual(scenario_panel.fallback_routes(), ("SELECTOR", "DIRECT", "TRANSIT", "REJECT"))

    def test_create_inactive_scenarios_without_a_pending_apply(self):
        active = {"main_proxy": "LOADBALANCE", "quick_scenario": "outside-ru"}
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            path = root / "rules" / "routing-settings.json"
            path.parent.mkdir()
            path.write_text(json.dumps(active), encoding="utf-8")
            with patch.object(configuration_draft, "ROOT", root), \
                    patch.object(routing_panel, "BASE", path.parent), \
                    patch.object(routing_panel, "SETTINGS", path), \
                    patch("durable_io.write", side_effect=lambda path, data: Path(path).write_bytes(data)), \
                    patch.object(scenario_panel, "fallback_routes", return_value=["SELECTOR", "DIRECT"]):
                def execute(payload):
                    return scenario_panel.save("scenario_create", parse_qs(payload["body"]))

                for number, name in enumerate(("", "Named scenario", ""), 1):
                    result = configuration_draft.stage(
                        urlencode({"action": "scenario_create", "name": name, "fallback": "DIRECT"}), execute)
                    self.assertEqual(result["created_scenario"], f"scenario-{number}")
                    self.assertFalse(result["pending"])
                settings = routing_panel.read_settings()
                self.assertEqual({key: settings[key] for key in active}, active)
                token = LANGUAGE.set("ru")
                try:
                    names = [scenario_panel.scenario_name(settings, key) for _, key in scenario_panel.user_scenarios(settings)]
                    self.assertEqual(names, ["Новый сценарий", "Named scenario", "Новый сценарий 3"])
                finally:
                    LANGUAGE.reset(token)

    def test_new_scenario_opens_the_full_editor_without_writing(self):
        settings = {"main_proxy": "DIRECT", "quick_scenario": "all"}
        with patch.object(routing_panel, "read_settings", return_value=settings), \
                patch.object(routing_panel, "write_settings") as write, \
                patch.object(service_routes_panel, "read_services", return_value=[]), \
                patch.object(geodata_panel, "entries", return_value={}), \
                patch("geodata_transport.routes", return_value=[]), \
                patch("vpn_balancers.route_labels", return_value={}), \
                patch.dict(sys.modules, dns_panel=dns_panel), \
                patch.object(dns_panel, "read_settings", return_value={"fake_ip": True, "servers": []}), \
                patch.object(dns_panel, "route_choices", return_value=["DIRECT"]):
            page = scenario_panel.render({"edit": ["new"]}, embedded=True)
            for marker in ('value="scenario_create"', 'name="fallback"', 'id="scenario-geodata-sources"',
                           'id="scenario-rule-results"', 'id="dns-table-form"', 'owner_scenario=new'):
                self.assertIn(marker, page)
            self.assertNotIn('create_scenario=', page)
            rule = service_routes_panel.render_services({"owner_scenario": ["new"]}, ["SELECTOR", "DIRECT"],
                                                        editor_only=True)
            self.assertIn('name="owner_scenario" value="new"', rule)
            write.assert_not_called()

    def test_first_section_save_persists_one_inactive_scenario_without_applying(self):
        from manage_ru_blocked import execute_queued_action

        source = {"test-source": {"name": "Test GeoDAT", "file": "test.dat"}}
        active = {"main_proxy": "LOADBALANCE", "quick_scenario": "all", "services_enabled": True}
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            rules = root / "rules"
            rules.mkdir()
            settings_path = rules / "routing-settings.json"
            settings_path.write_text(json.dumps(active), encoding="utf-8")
            service_path = rules / "service-routes.json"
            service_path.write_text("[]", encoding="utf-8")
            with patch.object(configuration_draft, "ROOT", root), \
                    patch.object(routing_panel, "BASE", rules), \
                    patch.object(routing_panel, "SETTINGS", settings_path), \
                    patch.object(service_routes_panel, "BASE", rules), \
                    patch.object(service_routes_panel, "DATA", service_path), \
                    patch("durable_io.write", side_effect=lambda path, data: Path(path).write_bytes(data)), \
                    patch.dict(sys.modules, dns_panel=dns_panel), \
                    patch("geodata_panel.entries", return_value=source), \
                    patch.object(service_routes_panel, "route_targets", return_value=["SELECTOR", "DIRECT"]):
                def stage(action, fields):
                    payload = {"action": action, "new_scenario_name": "Saved name",
                               "new_scenario_fallback": "SELECTOR", **fields}
                    return configuration_draft.stage(urlencode(payload), execute_queued_action)

                with self.assertRaises(RuntimeError):
                    stage("service_save", {"owner_scenario": "new", "name": "Invalid empty rule"})
                self.assertFalse(configuration_draft.status()["pending"])

                edits = [
                    ("service_save", {"owner_scenario": "new", "name": "Test rule", "domains": "example.test"}),
                    ("scenario_geodata_add", {"scenario": "new", "id": "test-source", "token": geodata_panel.TOKEN}),
                    ("scenario_dns_save", {"scenario": "new", "servers": json.dumps([
                        {"id": "dns-1", "name": "Test DNS", "address": "8.8.8.8", "route": "DIRECT", "enabled": True}
                    ])}),
                ]
                for number, (action, data) in enumerate(edits, 1):
                    saved = stage(action, data)
                    self.assertEqual(saved["created_scenario"], f"scenario-{number}")
                    self.assertFalse(saved["pending"])
                settings = routing_panel.read_settings()
                profiles = settings["scenario_profiles"]
                self.assertEqual(len(profiles), 3)
                for profile in profiles.values():
                    self.assertEqual((profile["name"], profile["fallback"]), ("Saved name", "SELECTOR"))
                stored_rules = service_routes_panel.read_services()
                self.assertEqual(stored_rules[0]["quick_scenario"], "scenario-1")
                self.assertEqual(quick_scenarios.service_rows(stored_rules, settings), [])
                self.assertEqual(profiles["scenario-2"]["geodata"]["included"], ["test-source"])
                self.assertEqual(profiles["scenario-3"]["dns"]["servers"][0]["address"], "8.8.8.8")
                self.assertEqual({key: settings[key] for key in active}, active)

    def test_inactive_scenario_save_preserves_the_rest_of_the_draft_and_recovers(self):
        from manage_ru_blocked import execute_queued_action

        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            rules = root / "rules"
            rules.mkdir()
            settings_path = rules / "routing-settings.json"
            settings_path.write_text('{"main_proxy": "DIRECT", "quick_scenario": "blocked"}', encoding="utf-8")
            service_path = rules / "service-routes.json"
            service_path.write_text("[]", encoding="utf-8")
            pending_rule = {"id": "shared", "name": "Shared pending rule", "domains": ["pending.test"], "target": "DIRECT"}
            with patch.object(configuration_draft, "ROOT", root), \
                    patch.object(routing_panel, "BASE", rules), \
                    patch.object(routing_panel, "SETTINGS", settings_path), \
                    patch.object(service_routes_panel, "BASE", rules), \
                    patch.object(service_routes_panel, "DATA", service_path), \
                    patch("durable_io.write", side_effect=lambda path, data: Path(path).write_bytes(data)), \
                    patch.object(service_routes_panel, "route_targets", return_value=["SELECTOR", "DIRECT"]):
                configuration_draft.stage("action=routing_save", lambda _: routing_panel.write_settings(
                    {"main_proxy": "LOADBALANCE", "quick_scenario": "blocked"}))
                configuration_draft.stage("action=service_save", lambda _: service_routes_panel.write_services([pending_rule]))
                body = urlencode({"action": "service_save", "owner_scenario": "new", "name": "New rule",
                                  "target": "DIRECT", "domains": "example.test", "new_scenario_name": "Saved"})
                with patch.object(configuration_draft, "finish_scenario_commit", side_effect=OSError):
                    with self.assertRaises(OSError):
                        configuration_draft.stage(body, execute_queued_action)
                state = configuration_draft.status()
                self.assertEqual(set(state["sections"]), {"routing-settings.json", "service-routes.json"})
                active = routing_panel.read_settings()
                self.assertEqual(active["main_proxy"], "DIRECT")
                self.assertEqual(active["scenario_profiles"]["scenario-1"]["name"], "Saved")
                self.assertEqual([rule["name"] for rule in service_routes_panel.read_services()], ["New rule"])
                manifest = configuration_draft.load()
                self.assertNotIn("scenario_commit", manifest)
                for name, entry in manifest["files"].items():
                    self.assertEqual(entry["baseline"], configuration_draft.digest(configuration_draft.active_bytes(name)))
                with configuration_draft.preview():
                    self.assertEqual(routing_panel.read_settings()["main_proxy"], "LOADBALANCE")
                    self.assertEqual([rule["name"] for rule in service_routes_panel.read_services()],
                                     ["Shared pending rule", "New rule"])
                configuration_draft.discard()
                self.assertFalse(configuration_draft.status()["pending"])
                self.assertEqual(routing_panel.read_settings()["scenario_profiles"]["scenario-1"]["name"], "Saved")
                self.assertEqual([rule["name"] for rule in service_routes_panel.read_services()], ["New rule"])
                def choose_scenario(_):
                    routing_panel.write_settings({**routing_panel.read_settings(), "quick_scenario": "scenario-1"})

                configuration_draft.stage("action=quick_scenario&scenario=scenario-1", choose_scenario, scenario=True)
                result = configuration_draft.stage("action=scenario_save&scenario=scenario-1&name=Edited",
                                                   execute_queued_action)
                self.assertTrue(result["pending"])
                self.assertEqual(routing_panel.read_settings()["quick_scenario"], "blocked")
                self.assertEqual(routing_panel.read_settings()["scenario_profiles"]["scenario-1"]["name"], "Saved")
                with configuration_draft.preview():
                    self.assertEqual(routing_panel.read_settings()["scenario_profiles"]["scenario-1"]["name"], "Edited")

    def test_clone_preserves_order_settings_and_separates_provider_files(self):
        settings = {"quick_scenario": "whitelist", "main_proxy": "LOADBALANCE",
                    "scenario_profiles": {"whitelist": {"name": "Preset", "fallback": "DIRECT",
                        "dns": {"fake_ip": False, "servers": []}, "geodata": {"sources": {"sid": "DIRECT"}}}}}
        provider = "GEO-" + "0" * 32 + "-ip"
        items = [{"name": "Shared rule"}, {"id": "original-one", "name": "First", "quick_scenario": "whitelist",
                  "target": "TRANSIT", "geo_sets": [provider]},
                 {"id": "original-two", "name": "Second", "quick_scenario": "whitelist",
                  "target": "TRANSIT", "geo_sources": [], "enabled": False}]
        import geodata_service_files
        import shutil
        with tempfile.TemporaryDirectory() as work:
            from_root = Path(work)
            with patch.object(geodata_service_files, "ROOT", from_root), \
                    patch.object(geodata_service_files, "replace", side_effect=shutil.move), \
                    patch.object(routing_panel, "write_settings"), \
                    patch.object(service_routes_panel, "read_services", return_value=items), \
                    patch.object(service_routes_panel, "write_services") as save:
                original_file = geodata_service_files.provider_file(provider)[0]
                original_file.write_bytes(b"provider data")
                scenario_panel.create_scenario("scenario_clone", {"scenario": ["whitelist"]}, settings)
                cloned = save.call_args.args[0][len(items):]
                self.assertEqual([row["name"] for row in cloned], ["First", "Second"])
                self.assertEqual({row["quick_scenario"] for row in cloned}, {"scenario-1"})
                self.assertNotEqual(cloned[0]["id"], items[1]["id"])
                self.assertFalse(cloned[1]["enabled"])
                cloned_provider = cloned[0]["geo_sets"][0]
                self.assertNotEqual(cloned_provider, provider)
                original_file.unlink()
                self.assertEqual(geodata_service_files.provider_file(cloned_provider)[0].read_bytes(), b"provider data")
        self.assertEqual(settings["quick_scenario"], "whitelist")
        self.assertEqual(quick_scenarios.scenario_kind(settings, "scenario-1"), "whitelist")
        self.assertEqual(quick_scenarios.fallback_target(settings, "scenario-1"), "DIRECT")
        clone = quick_scenarios.profile(settings, "scenario-1")
        clone["geodata"]["sources"]["sid"] = "SELECTOR"
        self.assertEqual(quick_scenarios.profile(settings, "whitelist")["geodata"]["sources"]["sid"], "DIRECT")

    def test_selecting_a_whitelist_clone_stages_its_own_scope_and_dns(self):
        settings = {"quick_scenario": "blocked", "main_proxy": "LOADBALANCE",
                    "scenario_profiles": {"scenario-1": {"base": "whitelist"}}}
        dns = {"bootstrap": ["192.168.1.1"], "servers": ["192.168.1.1"]}
        with patch.object(routing_panel, "read_settings", return_value=settings), \
                patch.object(routing_panel, "write_settings"), \
                patch.dict(sys.modules, dns_panel=dns_panel), \
                patch.object(dns_panel, "routeros_upstream_dns", return_value=dns), \
                patch.object(quick_scenarios, "prepare_vpn_sources") as prepare:
            quick_scenarios.stage("scenario-1", Mock())
        prepare.assert_called_once_with(quick_scenarios.WHITELIST_SOURCES, "scenario-1", unittest.mock.ANY, node_dns=dns)
        self.assertEqual(settings["quick_scenario"], "scenario-1")
        self.assertEqual(settings["whitelist_node_dns"], dns)
        template = (PACKAGE / "default-config.yaml").read_text(encoding="utf-8")
        runtime = quick_scenarios.compose(template, settings)
        self.assertIn("  - MATCH,SELECTOR\n  # END QUICK SCENARIO", runtime)
        self.assertNotIn("    - MATCH,fake-ip\n", runtime)
        pending = quick_scenarios.pending_exception_rules("scenario-1", [], {}, settings)
        self.assertTrue(all(row["id"].startswith("preset:scenario-1:") for row in pending))

    def test_whitelist_shows_edit_links_and_scope_before_preparation(self):
        settings = {"quick_scenario": "outside-ru"}
        shared = {"name": "Shared rule", "target": "SELECTOR"}
        token = LANGUAGE.set("ru")
        try:
            page = scenario_panel.render_rules("whitelist", settings, [shared], {}, str, "")
            labels = ("ru-whitelist-domain</a>", "ru-whitelist-ip</a>", "Маршрут по умолчанию")
            positions = [page.index(label) for label in labels]
            self.assertEqual(positions, sorted(positions))
            self.assertNotIn("Shared rule", page)
            self.assertNotIn("<th>Источник</th>", page)
            self.assertEqual(page.count("<td>TRANSIT</td>"), 2)
            self.assertEqual(page.count('aria-pressed="true">Включено'), 2)
            self.assertEqual(quick_scenarios.service_rows([shared], settings), [shared])

            edited = {"id": "prepared", "name": "Edited domains", "target": "DIRECT", "enabled": False,
                      "quick_scenario": "whitelist", "scenario_rule": "ru-whitelist-domain",
                      "conditions": {"kind": "DOMAIN-SUFFIX", "value": "hidden.example", "no_resolve": False}}
            page = scenario_panel.render_rules("whitelist", settings, [shared, edited], {}, str, "")
            self.assertIn('owner_scenario=whitelist#service-editor">Edited domains</a>', page)
            self.assertNotIn("ru-whitelist-domain", page)
            self.assertNotIn("hidden.example", page)
            self.assertEqual(page.count("<td>TRANSIT</td>"), 1)
            self.assertIn('aria-pressed="false">Отключено', page)
        finally:
            LANGUAGE.reset(token)

    def test_toggle_requires_scope_for_scenario_rules(self):
        settings = {"quick_scenario": "scenario-1", "main_proxy": "DIRECT",
                    "scenario_profiles": {"scenario-1": {"base": "custom"}}}
        owned = {"id": "owned", "name": "Office rule", "quick_scenario": "scenario-1", "enabled": True}
        shared = {"id": "shared", "name": "Shared rule", "enabled": True}
        action = {"action": ["service_toggle"], "service_id": ["owned"]}
        with patch.object(routing_panel, "read_settings", return_value=settings), \
                patch.object(service_routes_panel, "read_services", return_value=[owned, shared]), \
                patch.object(service_routes_panel, "apply_services") as apply:
            with self.assertRaisesRegex(ValueError, "в редакторе сценария"):
                service_routes_panel.handle_action(action)
            apply.assert_not_called()
            service_routes_panel.handle_action({**action, "owner_scenario": ["scenario-1"]})
            service_routes_panel.handle_action({**action, "service_id": ["shared"]})
        self.assertEqual(apply.call_count, 2)
        self.assertFalse(owned["enabled"])
        self.assertFalse(shared["enabled"])

    def test_edit_move_delete_virtual_rules_in_inactive_whitelist(self):
        settings = {"quick_scenario": "outside-ru", "main_proxy": "LOADBALANCE"}
        shared = {"id": "shared", "name": "Shared rule", "target": "SELECTOR"}
        items = [shared]
        sources = {name: {"name": name, "url": url, "behavior": behavior}
                   for name, url, behavior, _ in quick_scenarios.WHITELIST_SOURCES}
        def edit(action, rule, **fields):
            return service_routes_panel.handle_action({
                key: [value] for key, value in {"action": action, "owner_scenario": "whitelist",
                                                "service_id": "preset:" + rule, **fields}.items()
            })
        def save_rules(rows, _original, _message):
            items[:] = rows

        with patch.object(routing_panel, "read_settings", return_value=settings), \
                patch.object(routing_panel, "write_settings") as save_settings, \
                patch.object(geodata_panel, "entries", return_value=sources), \
                patch.object(geodata_panel, "handle") as download, \
                patch.object(service_routes_panel, "read_services", side_effect=lambda: items.copy()), \
                patch.object(service_routes_panel, "apply_services", side_effect=save_rules), \
                patch.object(service_routes_panel, "route_targets", return_value=["TRANSIT", "DIRECT"]):
            edit("service_move", "ru-whitelist-ip", direction="up")
            self.assertEqual([row["name"] for row in items], [
                "Shared rule", "ru-whitelist-ip", "ru-whitelist-domain",
            ])
            edit("service_save", "ru-whitelist-ip", name="Edited networks", target="TRANSIT",
                 geo_files_present="1", geo_file="ru-whitelist-ip")
            edit("service_toggle", "ru-whitelist-ip")
            edit("service_delete", "ru-whitelist-domain")
            self.assertEqual(settings["quick_scenario"], "outside-ru")
            self.assertEqual(quick_scenarios.service_rows(items, settings), [shared])
            self.assertEqual(quick_scenarios.pending_exception_rules("whitelist", items, sources, settings), [])
            edited = items[1]
            self.assertEqual(edited["name"], "Edited networks")
            self.assertFalse(edited["enabled"])
            self.assertEqual(edited["geo_sources"][0]["id"], "ru-whitelist-ip")
            self.assertTrue(edited["scenario_deferred"])
            save_settings.assert_called_once_with(settings)
            download.assert_not_called()
        with patch.object(routing_panel, "read_settings", return_value=settings), \
                patch.object(service_routes_panel, "read_services", return_value=items.copy()), \
                patch.object(service_routes_panel, "write_services") as write, \
                patch.object(service_routes_panel, "append_geo_sources") as prepare:
            selected = [(name, name, category, "TRANSIT", behavior)
                        for name, _, behavior, category in quick_scenarios.WHITELIST_SOURCES]
            quick_scenarios.prepare_geo_rules(selected, Mock(), preset="whitelist")
            prepare.assert_called_once()
            self.assertEqual(prepare.call_args.args[1], edited["geo_sources"])
            self.assertNotIn("scenario_deferred", write.call_args.args[0][1])
            self.assertFalse(write.call_args.args[0][1]["enabled"])

    def test_probe_uses_range_when_head_does_not_report_size(self):
        head = Mock(status=200, getheader=lambda name, default=None: default)
        chunk = Mock(status=206, getheader=lambda name, default=None:
                     "bytes 0-0/123456" if name == "Content-Range" else default)
        connections = [Mock(), Mock()]
        with patch.object(geodata_search, "_https_request",
                          side_effect=list(zip(connections, [head, chunk]))) as request:
            self.assertEqual(geodata_search.probe_size("https://example.test/data.mrs", Mock()), 123456)
        self.assertEqual(request.call_args_list[1].args[2]["Range"], "bytes=0-0")
        for conn, reply in zip(connections, [head, chunk]):
            conn.close.assert_called_once()
            reply.close.assert_called_once()
            reply.read.assert_not_called()

    def test_scenario_source_membership_preserves_library_and_old_routes(self):
        source_data = {"shared": {"name": "Shared GeoDAT", "url": "https://example.test/one.mrs"},
                       "other": {"name": "Other source", "url": "https://example.test/two.mrs"}}
        settings = {"quick_scenario": "all", "main_proxy": "LOADBALANCE",
                    "scenario_profiles": {"custom": {"geodata": {"route": "SELECTOR", "included": ["shared"]}}}}
        items = []

        def action(operation, **fields):
            payload = {name: [str(value)] for name, value in fields.items()}
            return scenario_panel.save_source("scenario_geodata_" + operation, {
                **payload, "scenario": ["custom"], "token": [geodata_panel.TOKEN],
            })

        with patch.object(geodata_panel, "entries", return_value=source_data), \
                patch.object(routing_panel, "read_settings", return_value=settings), \
                patch.object(routing_panel, "write_settings"), \
                patch.object(service_routes_panel, "read_services", return_value=items):
            with self.assertRaisesRegex(ValueError, "Добавьте источник GeoDAT"):
                service_routes_panel.change_geo_selection({"quick_scenario": "custom"},
                    {"geo_files_present": ["1"], "geo_file": ["other"]}, Mock(), [])
            action("add", id="other")
            self.assertEqual(quick_scenarios.sources_for("custom", source_data, items, settings), {"shared", "other"})
            self.assertEqual(quick_scenarios.source_route("shared", source_data, settings, "custom"), "SELECTOR")
            action("route", id="other", route="DIRECT")
            action("edit", id="other", name="New label", url=source_data["other"]["url"])
            values = quick_scenarios.profile(settings, "custom")["geodata"]
            self.assertNotIn("route", values)
            self.assertEqual(values["names"]["other"], "New label")
            items.append({"id": "test", "name": "With source", "quick_scenario": "custom",
                          "geo_sources": [{"id": "other", "category": "*"}]})
            with self.assertRaisesRegex(ValueError, "With source"):
                action("remove", id="other")
            items.clear()
            action("remove", id="other")
            self.assertEqual(quick_scenarios.sources_for("custom", source_data, items, settings), {"shared"})
            self.assertEqual(source_data["other"]["name"], "Other source")
            self.assertEqual(settings["quick_scenario"], "all")

    def test_replacing_url_of_builtin_source_updates_unprepared_rule(self):
        source_data = {name: {"name": name, "url": url, "behavior": behavior}
                       for name, url, behavior, _ in quick_scenarios.WHITELIST_SOURCES}
        settings = {"quick_scenario": "all", "main_proxy": "LOADBALANCE"}
        new_url = "https://example.test/replacement.mrs"
        def register(name, url, **_):
            source_data["replacement"] = {"name": name, "url": url}
            return "replacement"
        with patch.object(geodata_panel, "entries", return_value=source_data), \
                patch.object(geodata_panel, "register_source", side_effect=register), \
                patch.object(routing_panel, "read_settings", return_value=settings), \
                patch.object(routing_panel, "write_settings"), \
                patch.object(service_routes_panel, "read_services", return_value=[]), \
                patch.object(service_routes_panel, "write_services") as write:
            scenario_panel.save_source("scenario_geodata_edit", {
                "scenario": ["whitelist"], "token": [geodata_panel.TOKEN], "id": ["ru-whitelist-domain"],
                "name": ["Replacement"], "url": [new_url],
            })
        rules = write.call_args.args[0]
        self.assertEqual(rules[0]["geo_sources"][0]["id"], "replacement")
        self.assertEqual(rules[0]["target"], "TRANSIT")
        self.assertEqual(quick_scenarios.sources_for("whitelist", source_data, rules, settings),
                         {"replacement", "ru-whitelist-ip"})
        self.assertEqual(quick_scenarios.source_route("replacement", source_data, settings, "whitelist"), "SELECTOR")

    def test_editing_an_inactive_scenario_keeps_the_active_configuration(self):
        source = {"blocked": {"name": "blocked-from-ru", "url": "https://example.test/blocked.mrs"}}
        active = {"main_proxy": "LOADBALANCE", "quick_scenario": "all", "services_enabled": True}
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            path = root / "rules" / "routing-settings.json"
            path.parent.mkdir()
            path.write_text(json.dumps(active), encoding="utf-8")
            with patch.object(configuration_draft, "ROOT", root), \
                    patch.object(routing_panel, "BASE", path.parent), \
                    patch.object(routing_panel, "SETTINGS", path), \
                    patch("durable_io.write", side_effect=lambda path, data: Path(path).write_bytes(data)), \
                    patch.dict(sys.modules, dns_panel=dns_panel), \
                    patch("geodata_panel.entries", return_value=source), \
                    patch.object(service_routes_panel, "read_services", return_value=[]), \
                    patch.object(scenario_panel, "fallback_routes", return_value=["SELECTOR", "DIRECT"]):
                def stage(action, fields):
                    def execute(payload):
                        return scenario_panel.save(action, parse_qs(payload["body"]))
                    return configuration_draft.stage(urlencode({"action": action, "scenario": "blocked", **fields}), execute)

                stage("scenario_save", {"name": "Custom name", "fallback": "SELECTOR"})
                stage("scenario_geodata_route", {"token": geodata_panel.TOKEN, "id": "blocked", "route": "DIRECT"})
                stage("scenario_dns_save", {"servers": json.dumps([
                    {"id": "test", "name": "Test", "address": "8.8.8.8", "route": "DIRECT", "enabled": True}
                ])})
                self.assertEqual(routing_panel.read_settings(), active)
                self.assertEqual(json.loads(path.read_bytes()), active)
                with configuration_draft.preview():
                    draft = routing_panel.read_settings()
                    self.assertEqual(draft["quick_scenario"], "all")
                    self.assertEqual(quick_scenarios.profile(draft, "blocked")["fallback"], "SELECTOR")
                    self.assertEqual(quick_scenarios.download_route("blocked", source, "blocked"), "DIRECT")
                    self.assertIsNone(quick_scenarios.download_route("blocked", source))
                    self.assertFalse(quick_scenarios.profile(draft, "blocked")["dns"]["fake_ip"])
                configuration_draft.discard()
                self.assertFalse(configuration_draft.status()["pending"])

    def test_compiler_places_scenario_ipv4_and_domains_after_shared_rules(self):
        shared = {"name": "Shared", "target": "SELECTOR", "networks": ["93.184.216.0/24"]}
        owned = {"name": "Owned", "target": "TRANSIT", "quick_scenario": "outside-ru",
                 "networks": ["93.184.216.1/32"]}
        settings = {"quick_scenario": "outside-ru", "outside_ru_geodata": True,
                    "services_enabled": True, "main_proxy": "LOADBALANCE",
                    "scenario_profiles": {"outside-ru": {"fallback": "DIRECT", "dns": {"fake_ip": False}}}}
        base = (PACKAGE / "default-config.yaml").read_text(encoding="utf-8")
        base = base.replace("  # END SERVICE-ROUTES", "  - DOMAIN-SUFFIX,shared.test,SELECTOR\n"
                            + quick_scenarios.SCENARIO_SERVICE_START
                            + "  - DOMAIN-SUFFIX,owned.test,TRANSIT\n  # END SERVICE-ROUTES")
        with tempfile.TemporaryDirectory() as work, \
                patch.object(network_priority, "ROOT", Path(work)), \
                patch.object(network_priority, "write", side_effect=lambda path, data: path.write_bytes(data)), \
                patch.object(service_routes_panel, "read_services", return_value=[owned, shared]), \
                patch.object(routing_panel, "read_settings", return_value=settings), \
                patch("router_routes.read_targets", return_value={}), \
                patch("vpn_balancers.labels", return_value={}):
            composed = network_priority.apply(base)
            result = quick_scenarios.compose(composed, settings)
        expected = ["DOMAIN-SUFFIX,shared.test", network_priority.RULE_START, "DOMAIN-SUFFIX,owned.test",
                    network_priority.SCENARIO_RULE_START, quick_scenarios.RULES[0] + "\n"]
        offsets = [result.index(marker) for marker in expected]
        self.assertEqual(offsets, sorted(offsets))
        self.assertIn("  - MATCH,DIRECT", result.split(quick_scenarios.RULES[0] + "\n", 1)[1])
        self.assertIn("    - MATCH,real-ip", result)

    def test_explicit_dns_profile_beats_preset_mode_and_leaves_shared_settings(self):
        settings = {"quick_scenario": "whitelist", "services_enabled": True, "main_proxy": "LOADBALANCE",
                    "scenario_profiles": {"whitelist": {"dns": {"version": 2, "fake_ip": False, "servers": [
                        {"id": "one", "name": "Scenario DNS", "address": "1.1.1.1", "route": "DIRECT", "enabled": True}
                    ]}}}}
        with patch.object(routing_panel, "read_settings", return_value=settings):
            self.assertTrue(dns_panel.real_ip_default())
            self.assertEqual(dns_panel.read_settings()["servers"][0]["name"], "Scenario DNS")
