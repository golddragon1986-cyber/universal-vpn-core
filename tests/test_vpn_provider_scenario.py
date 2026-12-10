from copy import deepcopy
import json
from pathlib import Path
import sys
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

import proxy_manager
from configuration_draft import VIEW
from service_rule_conditions import expression, parse
import vpn_profile_runtime as runtime
import vpn_provider_scenario as scenario


def profile():
    return {
        "subscription": "sub", "source_label": "Example", "proxy": {"name": "profile-test", "port": 18601},
        "provider_profile": {
            "proxies": {"edge": {"name": "PROFILE-OUT-2"}},
            "rules": ["AND,((DST-PORT,443),(NETWORK,udp)),REJECT", "GEOIP,private,DIRECT,no-resolve",
                      "MATCH,PROFILE-POOL"],
            "bittorrent_positions": [1], "default_target": "DIRECT", "fallback_target": "REJECT",
            "dns": {"enable": True, "ipv6": False, "nameserver": ["https://dns.test/dns-query#PROFILE-OUT-2"]},
        },
    }


class ProviderScenarioTests(unittest.TestCase):
    def test_json_and_form_share_a_draft_until_the_batch_is_promoted(self):
        node = profile()
        db = {"nodes": [node]}
        channel = node["proxy"]["name"]
        draft = {"files": {}, "writing": True}
        token = VIEW.set(draft)
        try:
            with patch.object(proxy_manager, "read", return_value=db), \
                    patch.object(proxy_manager, "put") as put, patch.object(runtime, "ensure") as ensure:
                document = scenario.scenario_document(channel, scenario.editor_state(node))
                scenario.stage_save(channel, json.dumps(document), document=True)
                self.assertNotIn("scenario_changes", draft)

                document["name"] = "Staged name"
                document["fake_ip"] = True
                document["rules"][0]["conditions"]["children"][0]["value"] = "8443"
                scenario.stage_save(channel, json.dumps(document), document=True)
                self.assertEqual(scenario.editor_state(node)["name"], "Example")
                preview = scenario.editor_state(node, include_draft=True)
                self.assertEqual(preview["name"], "Staged name")
                self.assertTrue(preview["fake_ip"])
                self.assertIn("DST-PORT,8443", preview["rules"][0]["match"])

                scenario.stage_save(channel, json.dumps({**preview, "name": "Form name"}))
                working = deepcopy(db)
                changed = scenario.prepare_draft_apply(working, draft["scenario_changes"]["provider"])
                self.assertEqual(changed, working["nodes"])
                self.assertEqual(scenario.editor_state(changed[0])["name"], "Form name")
                self.assertTrue(scenario.editor_state(changed[0])["fake_ip"])
                self.assertEqual(scenario.editor_state(node)["name"], "Example")
                put.assert_not_called()
                ensure.assert_not_called()
        finally:
            VIEW.reset(token)

    def test_json_rejects_unowned_fields_and_draft_rejects_refreshed_profile(self):
        node = profile()
        db = {"nodes": [node]}
        channel = node["proxy"]["name"]
        draft = {"files": {}, "writing": True}
        token = VIEW.set(draft)
        try:
            with patch.object(proxy_manager, "read", return_value=db):
                document = scenario.scenario_document(channel, scenario.editor_state(node))
                for override in ({"id": "other-profile"}, {"proxies": {}}, {"references": {}},
                                 {"dns_groups": [{**document["dns_groups"][0], "password": "no"}]}):
                    with self.subTest(override=override), self.assertRaises(ValueError):
                        scenario.stage_save(channel, json.dumps({**document, **override}), document=True)
                self.assertNotIn("scenario_changes", draft)

                scenario.stage_save(channel, json.dumps({**document, "name": "Staged"}), document=True)
                node["provider_profile"]["proxies"]["edge"]["server"] = "refreshed.test"
                with self.assertRaisesRegex(ValueError, "после создания черновика"):
                    scenario.prepare_draft_apply(db, draft["scenario_changes"]["provider"])
                with self.assertRaisesRegex(ValueError, "после создания черновика"):
                    scenario.stage_save(channel, json.dumps(document), document=True)
                self.assertNotIn("provider_scenario", node)
        finally:
            VIEW.reset(token)

    def test_container_routes_preserve_profile_conditions_and_map_runtime_targets(self):
        node = profile()
        node["provider_profile"]["rules"].insert(2, "DOMAIN,example.test,PROFILE-OUT-2")
        node["provider_profile"]["rules"].append("GEOIP,ru,DIRECT,no-resolve")
        with patch.object(runtime, "_use_bittorrent", return_value=False):
            rows = scenario.route_rows(node, subscription_name="Plan VPN")

        self.assertEqual([(row["position"], row["match"], row["target"], row["target_label"], row["fallback"])
                          for row in rows], [
            (1, "AND,((DST-PORT,443),(NETWORK,udp))", "REJECT", "REJECT", False),
            (2, "GEOIP,private,no-resolve", "TRANSIT", "TRANSIT", False),
            (3, "DOMAIN,example.test", "PROFILE-OUT-2", "edge", False),
            (4, "MATCH", "PROFILE-POOL", "Plan VPN - Example", True),
        ])
        self.assertEqual([expression(row["conditions"]) for row in rows[:-1]],
                         [row["match"] for row in rows[:-1]])
        self.assertIsNone(rows[-1]["conditions"])

    def test_applied_container_routes_use_running_rules_without_inactive_saved_conditions(self):
        node = profile()
        running = ["PROTOCOL,bittorrent,DIRECT", "MATCH,DIRECT"]
        with patch.object(runtime, "running_profile_rules", return_value=(running, [])) as current:
            rows = scenario.route_rows(node, applied=True)

        current.assert_called_once_with(node)
        self.assertEqual([(row["match"], row["target"]) for row in rows],
                         [("PROTOCOL,bittorrent", "TRANSIT"), ("MATCH", "TRANSIT")])
        self.assertEqual(scenario.route_rows(None), [])

    def test_pool_label_uses_subscription_and_imported_profile_name(self):
        from vpn_provider_scenario_ui import render

        node = profile()
        node["source_label"] = "  Example profile  "
        node["provider_scenario"] = {"name": "Edited scenario"}
        state = scenario.editor_state(node, subscription_name="  Plan VPN  ")
        pool = next(target for target in state["targets"] if target["id"] == state["fallback"])
        self.assertEqual(pool, {"id": "PROFILE-POOL", "label": "Plan VPN - Example profile"})
        self.assertEqual(state["name"], "Edited scenario")
        self.assertEqual(state["revision"], scenario.editor_state(node)["revision"])
        page = render(node["proxy"]["name"], state)
        self.assertIn('<option value="PROFILE-POOL" selected>Plan VPN - Example profile</option>', page)
        self.assertIn('<option value="PROFILE-POOL">Plan VPN - Example profile</option>', page)
        self.assertIn('"id": "PROFILE-POOL", "label": "Plan VPN - Example profile"', page)

    def test_all_planvpn_rows_round_trip_through_standard_conditions(self):
        node = profile()
        model = node["provider_profile"]
        model["rules"] = [
            "AND,((DST-PORT,443),(NETWORK,udp)),REJECT",
            "OR,((GEOSITE,youtube),(GEOSITE,telegram),(GEOSITE,google-play),(GEOSITE,github)),PROFILE-POOL",
            "GEOIP,private,DIRECT,no-resolve",
            "GEOSITE,private,DIRECT",
            "OR,((DOMAIN-SUFFIX,ru),(DOMAIN-SUFFIX,su),(DOMAIN-SUFFIX,xn--p1ai),(GEOSITE,category-ru),"
            "(GEOSITE,apple),(GEOSITE,microsoft),(GEOSITE,steam),(GEOSITE,epicgames),(GEOSITE,twitch)),DIRECT",
            "GEOIP,ru,DIRECT,no-resolve",
            "MATCH,PROFILE-POOL",
        ]
        state = scenario.editor_state(node)
        self.assertEqual(len(state["rules"]), 7)
        self.assertEqual([expression(row["conditions"]) for row in state["rules"]],
                         [row["match"] for row in state["rules"]])
        self.assertEqual([(child["kind"], child["value"]) for child in state["rules"][5]["conditions"]["children"]], [
            ("DOMAIN-SUFFIX", "ru"), ("DOMAIN-SUFFIX", "su"), ("DOMAIN-SUFFIX", "xn--p1ai"),
            *(("GEOSITE", value) for value in ("category-ru", "apple", "microsoft", "steam", "epicgames", "twitch")),
        ])
        with patch.object(proxy_manager, "read", return_value={"nodes": [node]}), \
                patch.object(proxy_manager, "put") as put, patch.object(runtime, "ensure") as ensure:
            scenario.save("profile-test", json.dumps(state))
        put.assert_not_called()
        ensure.assert_not_called()

    def test_editing_standard_condition_replaces_match_and_keeps_route(self):
        node = profile()
        state = scenario.editor_state(node)
        state["rules"][0]["conditions"]["children"][0]["value"] = "8443"
        with patch.object(proxy_manager, "read", return_value={"nodes": [node]}), \
                patch.object(proxy_manager, "put") as put, patch.object(proxy_manager, "sync"), \
                patch.object(runtime, "apply_profile_updates"):
            scenario.save("profile-test", json.dumps(state))
        saved = put.call_args.args[1]["nodes"][0]
        self.assertEqual(runtime.profile_rules(runtime.profile_model(saved), bittorrent=True)[0],
                         "AND,((DST-PORT,8443),(NETWORK,udp)),REJECT")

    def test_address_transport_qualifiers_are_scoped_to_their_address(self):
        node = profile()
        state = scenario.editor_state(node)
        first = parse("DOMAIN,tcp.example")
        second = parse("DOMAIN,udp.example")
        third = parse("DOMAIN,any.example")
        qualified = {"kind": "OR", "children": [
            {"kind": "AND", "children": [first, parse("NETWORK,tcp"), parse("DST-PORT,443/8000-8050")]},
            {"kind": "AND", "children": [second, parse("NETWORK,udp")]},
            third,
        ]}
        state["rules"][0] = {"conditions": qualified, "target": "REJECT", "enabled": True}
        with patch.object(proxy_manager, "read", return_value={"nodes": [node]}), \
                patch.object(proxy_manager, "put") as put, patch.object(proxy_manager, "sync"), \
                patch.object(runtime, "apply_profile_updates"):
            scenario.save("profile-test", json.dumps(state))
        saved = put.call_args.args[1]["nodes"][0]
        self.assertEqual(runtime.profile_rules(runtime.profile_model(saved), bittorrent=True)[0],
                         "OR,((AND,((DOMAIN,tcp.example),(NETWORK,tcp),(DST-PORT,443/8000-8050))),"
                         "(AND,((DOMAIN,udp.example),(NETWORK,udp))),(DOMAIN,any.example)),REJECT")

    def test_invalid_new_transport_qualifiers_are_rejected_before_applying(self):
        node = profile()
        state = scenario.editor_state(node)
        with patch.object(proxy_manager, "read", return_value={"nodes": [node]}), \
                patch.object(proxy_manager, "put") as put, patch.object(runtime, "ensure") as ensure:
            for source in ("DST-PORT,0", "DST-PORT,65536", "DST-PORT,8443-443", "NETWORK,sctp"):
                with self.subTest(source=source), self.assertRaises(ValueError):
                    state["rules"][0]["conditions"] = {
                        "kind": "AND", "children": [parse("DOMAIN,example.test"), parse(source)],
                    }
                    scenario.save("profile-test", json.dumps(state))
        ensure.assert_not_called()
        put.assert_not_called()

    def test_transport_validation_leaves_inherited_provider_conditions_intact(self):
        previous = "DST-PORT,0"
        tree = parse(previous)
        self.assertEqual(scenario._submitted_match({"match": previous, "conditions": tree}, {previous: tree}), previous)
        qualified = {"kind": "AND", "children": [tree, parse("NETWORK,udp")]}
        self.assertEqual(scenario._submitted_match({"match": previous, "conditions": qualified}, {previous: tree}),
                         "AND,((DST-PORT,0),(NETWORK,udp))")

    def test_import_preserves_nested_match_order_and_distinct_default_and_pool_fallback(self):
        node = profile()
        state = scenario.editor_state(node)
        self.assertEqual(state["fallback"], "PROFILE-POOL")
        self.assertEqual([row["match"] for row in state["rules"]], [
            "AND,((DST-PORT,443),(NETWORK,udp))", "PROTOCOL,bittorrent", "GEOIP,private,no-resolve",
        ])
        self.assertEqual(state["dns"][0]["address"], "https://dns.test/dns-query#outbound:edge")
        self.assertEqual(runtime.profile_model(node)["fallback_target"], "REJECT")

    def test_legacy_direct_can_be_explicitly_changed_to_inherit_through_editor(self):
        node = profile()
        node["provider_profile"]["dns"]["nameserver"] = ["1.1.1.1"]
        state = scenario.editor_state(node)
        self.assertEqual(state["dns"][0]["address"], "1.1.1.1#DIRECT")

        payload = deepcopy(state)
        payload.update(fallback="outbound:edge", dns=[{"address": "1.1.1.1", "match": "", "enabled": True}])
        with patch.object(proxy_manager, "read", return_value={"nodes": [node]}), \
                patch.object(proxy_manager, "put") as put, patch.object(proxy_manager, "sync"), \
                patch.object(runtime, "apply_profile_updates"):
            scenario.save("profile-test", json.dumps(payload))
        saved = put.call_args.args[1]["nodes"][0]
        self.assertEqual(saved["provider_scenario"]["dns"][0]["address"], "1.1.1.1#INHERIT")
        runtime_model = runtime.profile_model(saved)
        self.assertEqual(runtime._profile_dns_config(runtime_model)["nameserver"], ["1.1.1.1#PROFILE-OUT-2"])

    def test_edits_follow_outbound_tags_after_feed_reorders_nodes(self):
        node = profile()
        state = scenario.editor_state(node)
        node["provider_scenario"] = {
            "rules": [{"match": "DOMAIN,example.test", "target": "outbound:edge", "enabled": True},
                      {**state["rules"][2], "enabled": False}],
            "dns": state["dns"],
        }
        node["provider_profile"]["proxies"]["edge"]["name"] = "PROFILE-OUT-3"
        effective = runtime.profile_model(node)
        self.assertEqual(runtime.profile_rules(effective, bittorrent=True),
                         ["DOMAIN,example.test,PROFILE-OUT-3", "MATCH,PROFILE-POOL"])
        self.assertEqual(effective["dns"]["nameserver"], ["https://dns.test/dns-query#PROFILE-OUT-3"])
        self.assertEqual(node["provider_profile"]["rules"][-1], "MATCH,PROFILE-POOL")

    def test_name_save_keeps_imported_rules_live_and_can_be_reset(self):
        initial = {"nodes": [profile()]}
        saved = deepcopy(initial)

        def persist(_path, db):
            saved.update(deepcopy(db))

        with patch.object(proxy_manager, "read", return_value=saved), \
                patch.object(proxy_manager, "put", side_effect=persist), \
                patch.object(proxy_manager, "sync"), patch.object(runtime, "apply_profile_updates"):
            state = scenario.editor_state(saved["nodes"][0])
            scenario.save("profile-test", json.dumps({**state, "name": "My scenario"}))
            self.assertEqual(saved["nodes"][0]["provider_scenario"], {"name": "My scenario"})
            node = saved["nodes"][0]
            node["provider_profile"]["rules"].insert(0, "DOMAIN,fresh.test,DIRECT")
            state = scenario.editor_state(node)
            self.assertEqual(state["rules"][0]["match"], "DOMAIN,fresh.test")
            scenario.save("profile-test", json.dumps({"revision": state["revision"], "reset": True}))
            self.assertNotIn("provider_scenario", saved["nodes"][0])

    def test_renaming_preserves_legacy_dns_override_and_listener(self):
        node = profile()
        node["provider_scenario"] = {"dns": [
            {"match": "+.test", "address": "8.8.8.8#DIRECT", "enabled": True},
        ]}
        state = scenario.editor_state(node)
        self.assertEqual(state["dns_groups"][0]["zones"], ["test"])
        payload = {key: value for key, value in state.items() if key != "dns"}
        with patch.object(proxy_manager, "read", return_value={"nodes": [node]}), \
                patch.object(proxy_manager, "put") as put, patch.object(proxy_manager, "sync"), \
                patch.object(runtime, "apply_profile_updates"):
            scenario.save("profile-test", json.dumps({**payload, "name": "Renamed"}))
        saved = put.call_args.args[1]["nodes"][0]
        self.assertNotIn("dns_groups", saved["provider_scenario"])
        self.assertEqual(saved["provider_scenario"]["dns"], node["provider_scenario"]["dns"])
        self.assertEqual(runtime.profile_direct_dns(saved), "udp://127.0.0.1:11401")

    def test_stale_and_unsupported_edits_do_not_apply(self):
        node = profile()
        state = scenario.editor_state(node)
        rows = [{"match": "AND,((NETWORK,tcp),(RULE-SET,external))", "target": "DIRECT", "enabled": True}]
        with patch.object(proxy_manager, "read", return_value={"nodes": [node]}), \
                patch.object(proxy_manager, "put") as put, patch.object(runtime, "ensure") as ensure:
            for payload in ({**state, "revision": "old"}, {**state, "rules": rows}):
                with self.assertRaises(ValueError):
                    scenario.save("profile-test", json.dumps(payload))
            put.assert_not_called()
            ensure.assert_not_called()

    def test_apply_failure_restores_saved_profile(self):
        old = {"nodes": [profile()]}
        state = scenario.editor_state(old["nodes"][0])
        payload = {**state, "fallback": "DIRECT"}
        with patch.object(proxy_manager, "read", return_value=old), \
                patch.object(proxy_manager, "put") as put, patch.object(runtime, "apply_profile_updates"), \
                patch.object(proxy_manager, "sync", side_effect=[RuntimeError(), None]):
            with self.assertRaisesRegex(ValueError, "Не удалось применить"):
                scenario.save("profile-test", json.dumps(payload))
        self.assertEqual(put.call_args_list[0].args[1]["nodes"][0]["provider_scenario"], {"fallback": "DIRECT"})
        self.assertEqual(put.call_args.args[1], old)
