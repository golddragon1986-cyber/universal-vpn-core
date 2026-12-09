from contextlib import nullcontext
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"))

import geodata_panel


PRIMARY = "https://primary.example/data"
BACKUP = "https://backup.example/data"
OTHER = "https://other.example/data"


class GeoDataMirrorsTests(unittest.TestCase):
    def test_registration_reuses_id_and_edit_updates_mirrors_in_place(self):
        items = {}
        with (patch.object(geodata_panel, "entries", return_value=items),
              patch.object(geodata_panel, "save_entries") as save):
            key = geodata_panel.register_source("Routes", PRIMARY, mirrors=f"\n{PRIMARY}\n{BACKUP}\n{BACKUP}\n")
            source = items[key]
            source.update(file="known.dat", behavior="domain", size=123, scenario_created=True)
            expected = source.copy()
            self.assertEqual(geodata_panel.source_urls(source), [PRIMARY, BACKUP])
            self.assertEqual(geodata_panel.register_source("Duplicate", PRIMARY, reuse=True, mirrors=[OTHER]), key)
            self.assertEqual(source, expected)
            self.assertEqual(save.call_count, 1)

            edit = {"operation": "set_mirrors", "id": key, "token": geodata_panel.TOKEN}
            geodata_panel.handle({**edit, "mirrors": f"{OTHER}\n{BACKUP}"})
            self.assertEqual(source, {**expected, "mirrors": [OTHER, BACKUP]})
            geodata_panel.handle({**edit, "mirrors": f"{OTHER}\n{BACKUP}"})
            self.assertEqual(save.call_count, 2)
            geodata_panel.handle(edit)
            self.assertEqual(geodata_panel.source_urls(source), [PRIMARY])
            self.assertEqual(save.call_count, 3)

    def test_requires_https_and_leaves_local_files_without_download_urls(self):
        for invalid in ["http://backup.example/data", "https://user@backup.example/data", "https://backup.example/x#fragment"]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                geodata_panel.parse_source_mirrors(invalid, PRIMARY)
        self.assertEqual(geodata_panel.source_urls({"file": "local.dat"}), [])

    def test_dat_refresh_uses_the_mirror_with_the_same_route_and_kind(self):
        routes = {"src": {"name": "Routes", "url": PRIMARY, "mirrors": [BACKUP],
                          "kind": "geodat", "behavior": "domain", "route": "SELECTOR"}}
        dial = object()

        def save_database(url, destination, *, progress, connect, expected_behavior):
            self.assertIs(connect, dial)
            self.assertEqual(expected_behavior, "domain")
            if url == PRIMARY:
                raise ValueError("Invalid primary database")
            destination.write_bytes(b"valid mirror")
            return "domain", 12

        with (tempfile.TemporaryDirectory() as work,
              patch.object(geodata_panel, "entries", return_value=routes),
              patch.object(geodata_panel, "ROOT", Path(work)),
              patch.object(geodata_panel, "connection_for", return_value=nullcontext(dial)) as connect,
              patch.object(geodata_panel, "save_entries"),
              patch("quick_scenarios.download_route", return_value=None),
              patch("geodata_search.save_database", side_effect=save_database) as download):
            geodata_panel.handle({"operation": "refresh", "id": "src", "token": geodata_panel.TOKEN})
            self.assertEqual([call.args[0] for call in download.call_args_list], [PRIMARY, BACKUP])
            self.assertEqual((Path(work) / routes["src"]["file"]).read_bytes(), b"valid mirror")
            connect.assert_called_once_with("SELECTOR", vpn_required=False, node_dns=None)
            self.assertEqual(geodata_panel.source_urls(routes["src"]), [PRIMARY, BACKUP])

    def test_mrs_refresh_retries_invalid_payload_and_preserves_source_fields(self):
        routes = {"src": {"name": "Routes", "url": PRIMARY + ".mrs", "mirrors": [BACKUP],
                          "kind": "mrs", "behavior": "ipcidr", "route": "DIRECT", "scenario_created": True}}
        dial = object()
        with (tempfile.TemporaryDirectory() as work,
              patch.object(geodata_panel, "entries", return_value=routes),
              patch.object(geodata_panel, "ROOT", Path(work)),
              patch.object(geodata_panel, "connection_for", return_value=nullcontext(dial)),
              patch.object(geodata_panel, "require"),
              patch.object(geodata_panel, "save_entries"),
              patch.object(geodata_panel, "write", side_effect=lambda path, data: path.write_bytes(data)),
              patch.object(geodata_panel, "download", side_effect=[b"bad", b"good"]) as download,
              patch.object(geodata_panel, "detect_behavior", side_effect=[ValueError("Invalid MRS"), "ipcidr"]),
              patch("quick_scenarios.download_route", return_value=None)):
            geodata_panel.handle({"operation": "refresh", "id": "src", "token": geodata_panel.TOKEN})
            self.assertEqual([call.args[0] for call in download.call_args_list], [PRIMARY + ".mrs", BACKUP])
            self.assertEqual((Path(work) / routes["src"]["file"]).read_bytes(), b"good")
            self.assertEqual(geodata_panel.source_urls(routes["src"]), [PRIMARY + ".mrs", BACKUP])
            self.assertTrue(routes["src"]["scenario_created"])

    def test_search_diagnostics_preserve_source_name_separately_from_message(self):
        from geodata_search import search

        name = "Напрямую — пользовательский источник"
        message = "Истекло время чтения GeoDAT."
        routes = {"src": {"name": name, "url": PRIMARY, "kind": "geodat"}}
        with patch("geodata_search.entries", return_value=routes), \
                patch("geodata_search.read_source", side_effect=ValueError(message)):
            result = search("example.test", "src")

        self.assertEqual(result["errors"], [f"{name} — {message}"])
        self.assertEqual(result["error_details"], [{"source": name, "message": message}])

    def test_source_name_links_to_the_edit_dialog_with_escaped_values(self):
        mirror = BACKUP + '?a=1&b="quoted"'
        row = geodata_panel.source_row({"name": "Routes & mirrors", "url": PRIMARY, "mirrors": [mirror]},
                                       "DIRECT", "", mirror_editor="src")
        self.assertIn('<a class="geodata-source-edit" href="#geodata-mirror-editor" aria-haspopup="dialog"', row)
        self.assertIn('data-geodata-mirror="src"', row)
        self.assertIn(f'data-primary="{PRIMARY}"', row)
        self.assertIn(f'data-mirrors="{BACKUP}?a=1&amp;b=&quot;quoted&quot;">Routes &amp; mirrors</a>', row)
        self.assertNotIn("<button", row)
