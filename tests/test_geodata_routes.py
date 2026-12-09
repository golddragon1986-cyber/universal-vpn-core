"""Verify that GeoDAT loading uses the configured or scenario-specific route."""

import importlib.util
import json
import re
import socket
import sys
import tempfile
import types
import unittest
from contextlib import nullcontext
from pathlib import Path
from unittest.mock import Mock, call, patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import geodata_panel
import geodata_search
import geodata_service_files
import geodata_transport
import quick_scenarios
import quick_speed
import routes_table_ui
from service_routes_panel import matching_services


class GeoDataRoutesTests(unittest.TestCase):
    def test_rule_lookup_matches_ip_in_manual_and_geodata_networks(self):
        provider = "GEO-" + "0" * 32 + "-ip"
        manual = {"name": "manual", "networks": ["192.0.2.0/25"]}
        imported = {"name": "imported", "geo_sets": [provider]}
        domain = {"name": "domain", "domains": ["example.test", "192.0.2.42.example.test"]}
        items = [manual, imported, domain]
        with tempfile.TemporaryDirectory() as work, \
                patch.object(geodata_service_files, "ROOT", Path(work)), \
                patch.object(routes_table_ui, "decode_mrs_networks") as decode:
            path, _, _ = geodata_service_files.provider_file(provider)
            path.write_bytes(b"stub")
            decode.side_effect = lambda _source, _format, dest: Path(dest).write_text("192.0.2.32/27\n")

            self.assertEqual(matching_services(items, " 192.0.2.42 "), [manual, imported])
            self.assertEqual(matching_services(items, "192.0.2.3"), [manual])
            self.assertEqual(matching_services(items, "192.0.2.250"), [])
            self.assertEqual(matching_services(items, "sub.example.test"), [domain])
        decode.assert_called_once()

    def test_clean_release_seeds_only_source_links_and_blocked_scenario_uses_telegram(self):
        builder_path = Path(__file__).resolve().parents[1] / "scripts" / "build-local-release.py"
        spec = importlib.util.spec_from_file_location("release_builder", builder_path)
        builder = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(builder)
        seed = builder.clean_seed()
        catalog = "default-state/geodata/sources.json"
        self.assertEqual(set(seed), {"default-services.json", catalog})
        self.assertEqual(json.loads(seed["default-services.json"]), [])
        sources = json.loads(seed[catalog])
        for source in sources.values():
            self.assertTrue(source["url"].startswith("https://"))
            self.assertNotIn("file", source)
            self.assertTrue(source["scenario_created"])
        with patch.object(geodata_panel, "entries", return_value=sources), \
                patch.object(quick_scenarios, "prepare_geo_rules") as prepare:
            quick_scenarios.prepare_blocked(Mock())
        self.assertEqual(prepare.call_args.kwargs["preset"], "blocked")
        selected = prepare.call_args.args[0]
        self.assertEqual([row[0] for row in selected], list(quick_scenarios.BLOCKED))
        telegram = sources[selected[-1][1]]
        self.assertEqual(telegram["behavior"], "ipcidr")
        self.assertTrue(telegram["url"].endswith("/telegram.mrs"))

    def test_scenario_sources_use_read_only_controls_even_without_rule_references(self):
        url = quick_scenarios.OUTSIDE_RU_SOURCES[1][1]
        sources = {
            "shipped": {"name": "Shipped source", "url": "https://example.test/shipped.mrs"},
            "preset": {"name": "Preset source", "url": url, "file": "preset.mrs", "route": "DIRECT"},
            "scenario": {"name": "Scenario source", "url": "https://example.test/scenario.mrs", "scenario_created": True},
            "manual": {"name": "Manual source", "url": "https://example.test/manual.mrs"},
        }
        with tempfile.TemporaryDirectory() as work:
            seed = Path(work) / "sources.json"
            seed.write_text('{"shipped": {}}', encoding="utf-8")
            with patch.object(geodata_panel, "DEFAULT_SOURCES", seed), \
                    patch.object(geodata_panel, "entries", return_value=sources), \
                    patch.object(geodata_panel, "source_rule_usage", return_value={}), \
                    patch.object(geodata_panel, "save_entries") as save, \
                    patch.object(geodata_panel, "routes", return_value=[]), \
                    patch("vpn_balancers.route_labels", return_value={}), \
                    patch("routing_panel.read_settings", return_value={
                        "quick_scenario": "outside-ru",
                        "scenario_profiles": {"outside-ru": {"geodata": {"included": ["shipped", "scenario"]}}},
                    }), \
                    patch("service_routes_panel.read_services", return_value=[]):
                page = geodata_panel.render()
                table_rows = re.findall(r"<tr\b.*?</tr>", page, re.S)
                for sid in ("shipped", "preset", "scenario"):
                    row = next(row for row in table_rows if sources[sid]["name"] in row)
                    self.assertIn('href="/?tab=scenarios&amp;edit=outside-ru" data-scenario-editor', row)
                    self.assertNotIn("geodata-action-remove", row)
                    self.assertNotIn("geodata-action-delete_file", row)
                    self.assertNotIn("geodata-route-form", row)
                    for operation in ("remove", "delete_file", "set_route"):
                        with self.assertRaises(ValueError) as error:
                            geodata_panel.handle({"id": sid, "token": geodata_panel.TOKEN, "operation": operation})
                        self.assertEqual(str(error.exception), geodata_panel._ui("Источник GeoDAT управляется сценарием."))
                preset = next(row for row in table_rows if "Preset source" in row)
                route = geodata_panel._ui("Основной маршрут")
                self.assertIn(f'title="{route}">{route}</span>', preset)
                manual = next(row for row in table_rows if "Manual source" in row)
                self.assertIn("geodata-action-remove", manual)
                self.assertIn("geodata-route-form", manual)
                self.assertNotIn("data-scenario-editor", manual)
                save.assert_not_called()

    def test_geodata_library_follows_the_applied_scenario_and_rules(self):
        import configuration_draft
        import routing_panel
        import service_routes_panel

        sources = {
            sid: {"name": sid, "scenario_created": True}
            for sid in ("applied-rule-source", "draft-rule-source", "inactive-scenario-source")
        }
        sources["manual-source"] = {"name": "manual-source"}
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            settings = root / "rules/routing-settings.json"
            rules = root / "rules/service-routes.json"
            with patch.object(configuration_draft, "ROOT", root), \
                    patch.object(routing_panel, "SETTINGS", settings), \
                    patch.object(service_routes_panel, "DATA", rules), \
                    patch.object(geodata_panel, "entries", return_value=sources), \
                    patch.object(geodata_panel, "routes", return_value=[]), \
                    patch("vpn_balancers.route_labels", return_value={}):
                configuration_draft.directory().mkdir(parents=True)
                profiles = {"outside-ru": {"name": "Applied & active"},
                            "whitelist": {"geodata": {"included": ["inactive-scenario-source"]}}}
                settings.write_text(json.dumps({"quick_scenario": "outside-ru", "scenario_profiles": profiles}))
                rules.write_text(json.dumps([{"name": "applied", "quick_scenario": "outside-ru",
                                              "geo_sources": [{"id": "applied-rule-source"}]}]))
                draft_settings = {"quick_scenario": "whitelist", "scenario_profiles": profiles}
                draft_rules = [{"name": "draft", "quick_scenario": "outside-ru",
                                "geo_sources": [{"id": "draft-rule-source"}]}]
                shadows = {settings.name: draft_settings, rules.name: draft_rules}
                manifest = {"files": {}, "revision": 0}
                for name, value in shadows.items():
                    filename = "data-" + name
                    (configuration_draft.directory() / filename).write_text(json.dumps(value))
                    manifest["files"][name] = {"file": filename}
                (configuration_draft.directory() / "manifest.json").write_text(json.dumps(manifest))

                with configuration_draft.preview():
                    page = geodata_panel.render()
                    self.assertEqual(routing_panel.read_settings()["quick_scenario"], "whitelist")

        self.assertIn("applied-rule-source", page)
        self.assertIn('aria-haspopup="dialog">Applied &amp; active</a>', page)
        self.assertNotIn('edit=whitelist"', page)
        self.assertIn("manual-source", page)
        self.assertIn("catalog-index", page)
        self.assertNotIn("draft-rule-source", page)
        self.assertNotIn("inactive-scenario-source", page)

    def test_subscription_scenario_replaces_ordinary_sources_but_keeps_shared_and_global(self):
        sources = {
            sid: {"name": sid, "url": f"https://example.test/{sid}.mrs", "scenario_created": True,
                  "route": "DIRECT"}
            for sid in ("ordinary-source", "other-source", "common-source")
        }
        sources["registered-source"] = {"name": "registered-source", "url": "https://example.test/global.mrs"}
        items = [
            {"name": "Ordinary owned rule", "quick_scenario": "blocked",
             "geo_sources": [{"id": "ordinary-source"}, {"id": "common-source"}]},
            {"name": "Other scenario rule", "quick_scenario": "whitelist",
             "geo_sources": [{"id": "other-source"}, {"id": "registered-source"}]},
            {"name": "Common rule", "geo_sources": [{"id": "common-source"}]},
        ]
        node = {"proxy": {"name": "profile-sweden"}, "provider_profile": {"rules": ["MATCH,PROFILE-POOL"]}}
        settings = {"quick_scenario": "blocked", "main_proxy": "CHANNEL-profile-sweden",
                    "scenario_profiles": {"blocked": {"geodata": {"route": "SELECTOR"}}}}
        with patch.object(geodata_panel, "entries", return_value=sources), \
                patch.object(geodata_panel, "routes", return_value=[]), \
                patch.object(geodata_panel, "source_rule_usage", return_value={"common-source": "Common rule"}), \
                patch("routing_panel.read_settings", return_value=settings), \
                patch("vpn_balancers.route_labels", return_value={}), \
                patch("proxy_manager.read", return_value={"nodes": [node]}), \
                patch("service_routes_panel.read_services", return_value=items):
            ordinary_page = geodata_panel.render()
            settings["subscription_scenario"] = "subscription:profile-sweden"
            subscription_page = geodata_panel.render()

        self.assertIn('href="/?tab=scenarios&amp;edit=blocked"', ordinary_page)
        self.assertIn("ordinary-source", ordinary_page)
        self.assertNotIn("ordinary-source", subscription_page)
        self.assertNotIn("other-source", subscription_page)
        self.assertIn("registered-source", subscription_page)
        self.assertIn("catalog-index", subscription_page)
        shared_row = next(row for row in re.findall(r"<tr\b.*?</tr>", subscription_page, re.S)
                          if "common-source" in row)
        self.assertNotIn("data-scenario-editor", shared_row)
        self.assertNotIn("geodata-action-remove", shared_row)
        direct = geodata_panel._ui("Напрямую (DIRECT)")
        self.assertIn(f'title="{direct}">{direct}</span>', shared_row)

    def test_registering_a_source_in_a_scenario_protects_only_new_sources(self):
        url = "https://example.test/manual.mrs"
        sources = {"manual": {"name": "Manual source", "url": url}}
        with patch.object(geodata_panel, "entries", return_value=sources), \
                patch.object(geodata_panel, "save_entries"):
            self.assertEqual(geodata_panel.register_source("Reused", url, reuse=True, scenario_created=True), "manual")
            self.assertNotIn("scenario_created", sources["manual"])
            sid = geodata_panel.register_source("New source", "https://example.test/new.mrs", scenario_created=True)
            self.assertTrue(sources[sid]["scenario_created"])

    def test_direct_is_default_and_vpn_only_uses_concrete_main_route(self):
        routing = types.SimpleNamespace(resolve_target=lambda route: "LOADBALANCE" if route == "SELECTOR" else route)
        speed = types.SimpleNamespace(listener=lambda route, **kwargs: nullcontext(18080))
        dns = types.SimpleNamespace(route_socket=lambda *args, **kwargs: ((args, kwargs), None))
        with patch.dict(sys.modules, routing_panel=routing, quick_speed=speed, dns_panel=dns), \
                patch.object(geodata_transport, "routes", return_value=["LOADBALANCE"]):
            with geodata_transport.connection_for() as connect:
                self.assertIs(connect, socket.create_connection)
            with geodata_transport.connection_for("SELECTOR", vpn_required=True) as connect:
                self.assertEqual(connect(("1.1.1.1", 443), 12),
                                 (("1.1.1.1", 443), {"listener_port": 18080, "timeout": 12}))
            with self.assertRaises(ValueError), geodata_transport.connection_for("DIRECT", vpn_required=True):
                self.fail("A VPN-only load must reject DIRECT")

    def test_refresh_override_keeps_source_preference(self):
        source = {"name": "example", "url": "https://example.com/rules.mrs",
                  "kind": "mrs", "behavior": "domain", "route": "DIRECT"}
        items = {"source_id": source}
        dial = object()
        with tempfile.TemporaryDirectory() as work, \
                patch.object(geodata_panel, "ROOT", Path(work)), \
                patch.object(geodata_panel, "entries", return_value=items), \
                patch.object(geodata_panel, "require"), \
                patch.object(geodata_panel, "detect_behavior", return_value="domain"), \
                patch.object(geodata_panel, "save_entries"), \
                patch.object(geodata_panel, "write"), \
                patch.object(geodata_panel, "connection_for", return_value=nullcontext(dial)) as transport, \
                patch.object(geodata_panel, "download", return_value=b"mrs") as download:
            geodata_panel.handle({"operation": "refresh", "token": geodata_panel.TOKEN, "id": "source_id"},
                                 vpn_route="SELECTOR")
        transport.assert_called_once_with("SELECTOR", vpn_required=True, node_dns=None)
        download.assert_called_once_with(source["url"], None, connect=dial)
        self.assertEqual(items["source_id"]["route"], "DIRECT")

    def test_remote_reads_keep_the_same_route_after_range_fallback(self):
        source = {"url": "https://example.com/geosite.dat", "route": "CHANNEL-test"}
        dial = object()
        reader = object()
        with patch.object(geodata_search, "connection_for", return_value=nullcontext(dial)) as transport, \
                patch.object(geodata_search, "read_url_parallel", return_value=None) as ranged, \
                patch.object(geodata_search, "read_url", return_value="result") as read:
            self.assertEqual(geodata_search.read_source(source, reader), "result")
        transport.assert_called_once_with("CHANNEL-test")
        ranged.assert_called_once_with(source["url"], reader, connect=dial)
        read.assert_called_once_with(source["url"], reader, connect=dial)

    def test_category_mirror_restarts_partial_collection_from_empty(self):
        primary = "https://example.test/geosite.dat"
        mirror = "https://mirror.example.test/geosite.dat"
        source = {"kind": "geodat", "url": primary, "mirrors": [mirror], "route": "CHANNEL-test"}
        dial = object()

        def category_records(url, _name, *, allow_reverse):
            self.assertFalse(allow_reverse)
            if url == primary:
                yield "domains", "partial.example"
                raise ValueError("Invalid GeoDAT record")
            yield "domains", "complete.example"

        def read(url, reader, *, connect):
            self.assertIs(connect, dial)
            return reader(url)

        with tempfile.TemporaryDirectory() as work, \
                patch.object(geodata_panel, "entries", return_value={"source": source}), \
                patch.object(geodata_service_files, "ROOT", Path(work)), \
                patch.object(geodata_search, "connection_for", return_value=nullcontext(dial)) as transport, \
                patch.object(geodata_search, "read_url_parallel", return_value=None), \
                patch.object(geodata_search, "read_url", side_effect=read) as stream, \
                patch.object(geodata_search, "read_category_records", side_effect=category_records), \
                patch.object(geodata_search, "decode_rule", side_effect=lambda record: record):
            result = geodata_service_files.compile_category("source", "category", inline_limit=10)

        self.assertEqual(result, ([], 1, [("domains", "complete.example")]))
        self.assertEqual([attempt.args[0] for attempt in stream.call_args_list], [primary, mirror])
        transport.assert_called_once_with("CHANNEL-test")

    def test_probe_uses_mirrors_in_order_until_one_responds(self):
        primary, *mirrors = [f"https://{host}.example.test/geosite.dat" for host in ("main", "first", "second")]
        source = {"url": primary, "mirrors": mirrors}
        dial = object()
        with patch.object(geodata_search, "probe_size", side_effect=[OSError(), None]) as probe:
            self.assertIsNone(geodata_search.probe_source_size(source, dial))
        self.assertEqual(probe.call_args_list, [call(primary, dial), call(mirrors[0], dial)])

    def test_invalid_database_type_does_not_replace_existing_file(self):
        with tempfile.TemporaryDirectory() as work, \
                patch.object(geodata_search, "read_url", return_value=("ipcidr", 100)):
            destination = Path(work) / "database.dat"
            destination.write_bytes(b"existing geosite")
            with self.assertRaisesRegex(ValueError, "GeoSite"):
                geodata_search.save_database("https://example.test/geosite.dat", destination,
                                             expected_behavior="domain")
            self.assertEqual(destination.read_bytes(), b"existing geosite")
            self.assertEqual(list(destination.parent.iterdir()), [destination])

    def test_outside_ru_requests_vpn_for_both_geodata_files(self):
        sources = {name: {"name": name, "url": url, "behavior": behavior}
                   for name, url, behavior, _ in quick_scenarios.OUTSIDE_RU_SOURCES}
        service = types.SimpleNamespace(read_services=list, write_services=Mock(),
                                        geo_service_rules=lambda *args, **kwargs: ({}, []),
                                        geo_inline_rules=Mock(return_value={}), merge_geo_inline=Mock())
        with patch.dict(sys.modules, service_routes_panel=service), \
                patch.object(geodata_panel, "entries", return_value=sources), \
                patch.object(geodata_panel, "handle") as handle:
            quick_scenarios.prepare_outside_ru(lambda _message: None)
        self.assertEqual(len(handle.call_args_list), 2)
        for name, call in zip(sources, handle.call_args_list):
            self.assertEqual(call.args[0]["id"], name)
            self.assertEqual(call.kwargs["vpn_route"], "SELECTOR")

    def test_main_route_in_wizard_uses_pending_selection(self):
        import configuration_draft
        import routing_panel

        listener = Mock(return_value=nullcontext(18080))
        with tempfile.TemporaryDirectory() as work, \
                patch.object(configuration_draft, "ROOT", Path(work)), \
                patch.object(routing_panel, "SETTINGS", Path(work) / "rules/routing-settings.json"), \
                patch.object(geodata_transport, "routes", return_value=["CHANNEL-vpn"]), \
                patch.object(quick_speed, "listener", listener), \
                patch.dict(sys.modules, dns_panel=types.SimpleNamespace(route_socket=lambda: None)):
            path = configuration_draft.directory()
            path.mkdir(parents=True)
            (path / "route.json").write_text('{"main_proxy":"CHANNEL-vpn"}')
            (path / "manifest.json").write_text('{"files":{"routing-settings.json":{"file":"route.json"}}}')
            self.assertEqual(routing_panel.resolve_target("SELECTOR"), "DIRECT")
            with configuration_draft.preview(), geodata_transport.connection_for("SELECTOR", vpn_required=True):
                pass
        listener.assert_called_once_with("CHANNEL-vpn", vpn_only=True, node_dns=None)

    def test_vpn_only_removes_direct_failover_from_generated_groups(self):
        section = ('proxy-groups:\n  - name: LOADBALANCE\n    proxies:\n      - DIRECT\n'
                   '  - {"name": "Pool", "proxies": ["CHANNEL-test", "DIRECT"]}')
        result = quick_speed.vpn_group_config(section)
        self.assertIn("      - REJECT", result)
        self.assertIn('"proxies": ["CHANNEL-test", "REJECT"]', result)
