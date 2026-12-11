from copy import deepcopy
from html import unescape
import json
from pathlib import Path
import re
import sys
import tempfile
import unittest
from unittest.mock import patch
from urllib.parse import urlencode

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))
import configuration_draft
import dns_panel
import profile_scenario_store
import proxy_manager
import routing_panel
import scenario_manual_json
import scenario_panel
import scenario_subscription_clone as clone
import service_routes_panel
from ui_i18n import LANGUAGE
from vpn_provider_scenario import editor_state


KEY = "subscription:test-profile"


def subscription():
    node = {
        "subscription": "sub", "source_label": 'Provider <test> & "demo"', "balance": False,
        "proxy": {"name": "test-profile", "port": 18601},
        "provider_profile": {
            "proxies": {"test2-node-1": {"name": "PROFILE-OUT-1", "password": "do-not-export"}},
            "rules": ["AND,((DST-PORT,443),(NETWORK,udp)),REJECT", "GEOIP,private,DIRECT,no-resolve",
                      "GEOSITE,category-test,PROFILE-OUT-1", "DOMAIN-SUFFIX,example.org,PROFILE-POOL",
                      "MATCH,DIRECT"],
            "bittorrent_positions": [1],
            "dns": {"enable": True, "ipv6": False,
                    "nameserver": ["https://one.example/dns-query#DIRECT", "1.1.1.1#DIRECT"]},
            "fake_ip": True,
        },
    }
    return {"nodes": [node], "subscriptions": {"sub": {"name": "Test", "url": "private-url"}}}


class SubscriptionCloneTests(unittest.TestCase):
    def test_preview_is_lazy_escaped_and_uses_side_draft(self):
        db = subscription()
        node = db["nodes"][0]
        with tempfile.TemporaryDirectory() as work, patch.object(profile_scenario_store, "ROOT", Path(work)):
            path = Path(work) / profile_scenario_store.DIRECTORY
            with patch.object(profile_scenario_store, "write", side_effect=lambda path, data: Path(path).write_bytes(data)):
                db["nodes"][0] = profile_scenario_store._compact_node(node, path)
            with patch.object(profile_scenario_store, "_load", side_effect=AssertionError("unexpected policy load")):
                listing = scenario_panel.render_subscription_rows("", "", db)
            self.assertIn("edit=clone-subscription%3Atest-profile", listing)
            self.assertNotIn("do-not-export", listing)
            view = {"files": {}, "scenario_changes": {"provider": {"test-profile": {
                "baseline": editor_state(node)["revision"], "edits": {"name": "<Draft>", "fake_ip": False,
                    "rules": [{"match": "DOMAIN,draft.example", "target": "PROFILE-POOL", "enabled": False}]}}}}}
            token = configuration_draft.VIEW.set(view)
            try:
                with patch.object(profile_scenario_store, "_load", wraps=profile_scenario_store._load) as read:
                    preview = clone.render_preview({}, db, KEY, str)
                    self.assertEqual(read.call_count, 1)
                self.assertIn("&lt;Draft&gt;", preview)
                self.assertIn('name="action" value="scenario_clone"', preview)
                self.assertNotIn("private-url", preview)
                self.assertNotIn("do-not-export", preview)
                converted = clone.prepare(db, KEY)
                self.assertFalse(converted.values["dns"]["fake_ip"])
                self.assertEqual(len(converted.rules), 1)
                self.assertFalse(converted.rules[0]["enabled"])
                view["scenario_changes"]["provider"]["test-profile"]["baseline"] = "stale"
                with self.assertRaisesRegex(ValueError, "после создания черновика"):
                    clone.prepare(db, KEY)
            finally:
                configuration_draft.VIEW.reset(token)
            self.assertNotIn("rules", db["nodes"][0]["provider_profile"])

    def test_confirmed_copy_is_staged_and_editable_without_source(self):
        from manage_ru_blocked import execute_queued_action

        db = subscription()
        original = deepcopy(db)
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
                    patch.object(routing_panel, "BASE", rules), patch.object(routing_panel, "SETTINGS", settings_path), \
                    patch.object(service_routes_panel, "BASE", rules), patch.object(service_routes_panel, "DATA", service_path), \
                    patch("durable_io.write", side_effect=lambda path, data: Path(path).write_bytes(data)), \
                    patch.object(proxy_manager, "read", return_value=db), patch("geodata_panel.entries", return_value={}):
                page = clone.render_preview(active, db, KEY, str)
                fields = {key: unescape(value) for key, value in re.findall(r'name="([^"]+)" value="([^"]+)"', page)}
                fields["name"] = "Independent"
                result = configuration_draft.stage(urlencode(fields), execute_queued_action)
                self.assertTrue(result["pending"])
                self.assertEqual(routing_panel.read_settings(), active)
                self.assertEqual(service_routes_panel.read_services(), [])
                self.assertEqual(db, original)
                db.clear()
                with configuration_draft.preview():
                    settings = routing_panel.read_settings()
                    services = service_routes_panel.read_services()
                    self.assertEqual(settings["quick_scenario"], "all")
                    document = scenario_manual_json.document("scenario-1", settings, services, {})
                self.assertNotIn("do-not-export", json.dumps(document))
                self.assertNotIn("test2-node-1", json.dumps(document))
                self.assertNotIn("private-url", json.dumps(document))
                self.assertEqual(document["profile"]["fallback"], "TRANSIT")
                self.assertEqual(document["profile"]["name"], "Independent")
                self.assertEqual(document["profile"]["base"], "custom")
                dns = document["profile"]["dns"]
                self.assertTrue(dns["fake_ip"])
                self.assertEqual(dns["groups"][0]["route"], "DIRECT")
                self.assertEqual(dns["groups"][0]["addresses"], ["https://one.example/dns-query", "1.1.1.1"])
                self.assertEqual([row["target"] for row in services], ["REJECT", "TRANSIT", "TRANSIT", "SELECTOR", "SELECTOR"])
                self.assertEqual(len({row["id"] for row in services}), 5)
                self.assertTrue(all(row["scenario_custom"] and not row["routeros_export"] for row in services))
                self.assertEqual(services[0]["conditions"]["kind"], "AND")
                self.assertTrue(services[2]["conditions"]["no_resolve"])
                document["rules"][0]["enabled"] = False
                configuration_draft.stage(urlencode({"action": "scenario_json_save", "scenario": "scenario-1",
                                                     "scenario_json": json.dumps(document)}), execute_queued_action)
                with configuration_draft.preview():
                    self.assertFalse(service_routes_panel.read_services()[0]["enabled"])

    def test_partial_dns_never_expands_a_scoped_group_and_warns_before_save(self):
        db = subscription()
        model = db["nodes"][0]["provider_profile"]
        model["rules"][-1] = "MATCH,PROFILE-OUT-1"
        model["rules"].insert(0, "RULE-SET,external,REJECT")
        model["dns"].update(**{"nameserver-policy": {
            "+.ru": ["1.1.1.1#DIRECT"], "geosite:category-test": ["2.2.2.2#DIRECT"],
            "explicit.test": ["3.3.3.3#PROFILE-POOL"]},
            "nameserver": ["https://dns.example/dns-query#INHERIT", "system#DIRECT"]})
        converted = clone.prepare(db, KEY)
        self.assertEqual(converted.values["fallback"], "SELECTOR")
        self.assertEqual([(group["zones"], group["route"]) for group in converted.values["dns"]["groups"]],
                         [(["ru"], "DIRECT"), (["full:explicit.test"], "SELECTOR"), ([], "SELECTOR")])
        self.assertNotIn("2.2.2.2", json.dumps(converted.values))
        self.assertEqual(len(converted.rules), 5)
        for language, word in (("ru", "пропустит"), ("en", "omit")):
            token = LANGUAGE.set(language)
            try:
                page = clone.render_preview({}, db, KEY, str)
                self.assertIn(word, page)
                self.assertIn("GeoSite", page)
                self.assertIn("TRANSIT", page)
                self.assertIn("Provider &lt;test&gt;", page)
            finally:
                LANGUAGE.reset(token)

    def test_stale_preview_and_orphaned_profile_cannot_write(self):
        db = subscription()
        revision = clone.prepare(db, KEY).revision
        db["nodes"][0]["provider_profile"]["rules"][-1] = "MATCH,REJECT"
        with patch.object(proxy_manager, "read", return_value=db), patch.object(routing_panel, "write_settings") as save:
            with self.assertRaisesRegex(ValueError, "изменился"):
                scenario_panel.clone_scenario({}, KEY, revision=revision)
            db["subscriptions"].clear()
            with self.assertRaisesRegex(ValueError, "не найден"):
                scenario_panel.clone_scenario({}, KEY, revision=revision)
            save.assert_not_called()

    def test_fake_ip_without_provider_resolvers_uses_a_copy_of_shared_dns(self):
        db = subscription()
        db["nodes"][0]["provider_profile"]["dns"] = {}
        shared = {"groups": [{"id": "shared", "name": "DNS", "addresses": ["9.9.9.9"], "enabled": True,
                              "mode": "parallel", "route": "DIRECT", "zones": [], "fake_ip": None}]}
        with patch.object(dns_panel, "read_settings", return_value=shared):
            dns = clone.prepare(db, KEY).values["dns"]
        self.assertTrue(dns["fake_ip"])
        self.assertEqual(dns["groups"], shared["groups"])
        self.assertIsNot(dns["groups"][0], shared["groups"][0])
