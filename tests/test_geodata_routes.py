"""Verify that GeoDAT loading uses the configured or scenario-specific route."""

import socket
import sys
import tempfile
import types
import unittest
from contextlib import nullcontext
from pathlib import Path
from unittest.mock import Mock, patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import geodata_panel
import geodata_search
import geodata_service_files
import geodata_transport
import quick_scenarios
import quick_speed
import routes_table_ui
from builtin_geodata import TELEGRAM_IP, telegram_ip_source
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

    def test_panel_update_installs_local_telegram_set_once(self):
        source_id, source = telegram_ip_source()
        original = {"existing": {"name": "local-source", "route": "DIRECT"}}
        with tempfile.TemporaryDirectory() as work, \
                patch.object(geodata_panel, "ROOT", Path(work)), \
                patch.object(geodata_panel, "write", side_effect=lambda path, data: path.write_bytes(data)):
            geodata_panel.save_entries(original)
            geodata_panel.seed_telegram_ip()
            geodata_panel.seed_telegram_ip()
            self.assertEqual(geodata_panel.entries(), {**original, source_id: source})
            self.assertEqual((Path(work) / source["file"]).read_bytes(), TELEGRAM_IP)
            geodata_panel.save_entries(original)
            geodata_panel.seed_telegram_ip()
            self.assertEqual(geodata_panel.entries(), original)

    def test_panel_update_preserves_an_existing_telegram_source(self):
        original = {"user": {"name": "Telegram-IP", "url": "https://example.com/telegram.mrs"}}
        with tempfile.TemporaryDirectory() as work, \
                patch.object(geodata_panel, "ROOT", Path(work)), \
                patch.object(geodata_panel, "write", side_effect=lambda path, data: path.write_bytes(data)):
            geodata_panel.save_entries(original)
            geodata_panel.seed_telegram_ip()
            self.assertEqual(geodata_panel.entries(), original)
            self.assertEqual(list(Path(work).glob("*.mrs")), [])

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
