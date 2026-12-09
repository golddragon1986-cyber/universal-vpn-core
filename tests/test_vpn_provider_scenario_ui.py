import json
from pathlib import Path
import re
import sys
import unittest
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import ui_i18n
import service_routes_panel
from vpn_profile_config import POOL
from vpn_provider_scenario_ui import editor_url, render


class ProviderScenarioUiTests(unittest.TestCase):
    def test_editor_bootstraps_ordered_rules_and_localizes_builtin_target(self):
        state = {
            "name": 'Example <profile> & "name"',
            "revision": "v1",
            "custom": True,
            "targets": [{"id": POOL, "label": "Пул профиля"}, {"id": "DIRECT", "label": "DIRECT"}],
            "rules": [
                {"match": "DST-PORT,443", "target": POOL, "enabled": True,
                 "conditions": {"kind": "DST-PORT", "value": "443", "no_resolve": False}},
                {"match": "DOMAIN-KEYWORD,</script>", "target": "DIRECT", "enabled": False},
            ],
            "fallback": "DIRECT",
            "dns": [{"match": "+.example.test", "address": "8.8.8.8", "enabled": True}],
            "ipv6": True,
            "geodata": [{"name": "<geo>", "used": True, "size": None,
                         "url": "https://example.test/geo", "mirror": "javascript:alert(1)"}],
        }
        language = ui_i18n.LANGUAGE.set("en")
        try:
            page = render('example"channel', state)
        finally:
            ui_i18n.LANGUAGE.reset(language)

        raw_data = re.search(r'<script type="application/json" id="provider-scenario-data">(.*?)</script>', page)[1]
        data = json.loads(raw_data)
        self.assertEqual(data["rules"], state["rules"])
        self.assertEqual(data["dns"], state["dns"])
        self.assertEqual(data["targets"][0]["label"], "Profile pool")
        self.assertIn('data-provider-channel="example&quot;channel"', page)
        self.assertIn('value="Example &lt;profile&gt; &amp; &quot;name&quot;"', page)
        self.assertIn('<option value="DIRECT" selected>DIRECT</option>', page)
        self.assertIn('data-provider-condition-editor', page)
        self.assertIn('<thead><tr><th>Order</th><th>Rule</th><th>Entries</th><th>Route</th>', page)
        self.assertIn('<tbody id="provider-rule-rows"></tbody><tfoot>', page)
        self.assertIn('<table class="dns-servers-table">', page)
        self.assertIn('id="provider-dns-rows"', page)
        self.assertNotIn('id="provider-rule-match"', page)
        self.assertIn('name="ipv6" checked', page)
        self.assertIn('<td>&lt;geo&gt;</td>', page)
        self.assertIn('href="https://example.test/geo"', page)
        self.assertNotIn('href="javascript:', page)
        self.assertNotIn('data-provider-reset disabled', page)

    def test_missing_profile_cannot_submit(self):
        page = render("missing", None)
        self.assertIn('role="alert"', page)
        self.assertIn('href="/?tab=vpn&amp;view=subscriptions"', page)
        self.assertNotIn('id="provider-scenario-form"', page)

    def test_primary_profile_rules_keep_native_rules_and_last_fallback(self):
        profile = {
            "name": "Subscription <auto>",
            "revision": "current",
            "targets": [{"id": POOL, "label": "planvpn - Auto"}, {"id": "DIRECT", "label": "DIRECT"}],
            "rules": [
                {"name": "  Imported <rule>  ", "conditions": {"kind": "GEOSITE", "value": "github", "no_resolve": False},
                 "target": POOL, "enabled": True},
                {"match": "NEW-KIND,<tag>", "target": "DIRECT", "enabled": False},
            ],
            "fallback": "DIRECT",
        }
        native_rule = {"id": "ordinary", "name": "Native rule", "target": "DIRECT", "domains": ["test.example"]}
        native_items = [native_rule, {
            "id": "second", "name": "Native after", "target": "SELECTOR",
            "conditions": {"kind": "DST-PORT", "value": "42424", "no_resolve": False},
        }]
        settings = {"main_proxy": "CHANNEL-auto", "services_enabled": True}
        context = {"channel": 'auto"channel', "state": profile, "applied": False, "active_name": "Other <profile>"}
        language = ui_i18n.LANGUAGE.set("ru")
        try:
            with (
                patch("routing_panel.read_settings", return_value=settings),
                patch.object(service_routes_panel, "read_services", return_value=native_items),
                patch("vpn_balancers.route_labels", return_value={}),
                patch.object(service_routes_panel, "matching_services", return_value=[native_rule]),
            ):
                page = service_routes_panel.render_services({}, ["DIRECT"], profile_rules=context)
                leaving = service_routes_panel.render_services({}, ["DIRECT"], profile_rules={
                    **context, "leaving": True, "applied": True, "active_name": None,
                })
                found = service_routes_panel.render_services({"service_domain": ["test.example"]}, ["DIRECT"],
                                                            profile_rules=context)
        finally:
            ui_i18n.LANGUAGE.reset(language)

        self.assertIn('Subscription &lt;auto&gt;', page)
        self.assertIn('Other &lt;profile&gt;', page)
        self.assertIn('из черновика вступят в силу после применения', page)
        self.assertIn('data-scenario-editor aria-haspopup="dialog"', page)
        self.assertIn('profile_scenario=auto%22channel', page)
        self.assertIn('return_tab=services', page)
        self.assertIn('profile_rule=1&amp;profile_revision=current', page)
        self.assertRegex(page, r'>Правило 2</a></td><td><a [^>]+>Subscription &lt;auto&gt;</a></td>'
                               r'<td>—</td><td>DIRECT \(TRANSIT\)</td><td>—</td><td>—</td>'
                               r'<td><span class="state-toggle state-off">Отключено</span></td>')
        self.assertRegex(page, r'>Imported &lt;rule&gt;</a></td><td><a [^>]+>Subscription &lt;auto&gt;</a></td><td>1</td>')
        self.assertIn('state-toggle state-off">Отключено', page)
        self.assertNotIn('Открыть настройки профиля', page)
        self.assertNotIn('id="provider-scenario-form"', page)
        table = page.split('<table class="configured-services">', 1)[1].split('</table>', 1)[0]
        self.assertIn('<th>Правило</th><th>Сценарий</th>', table)
        self.assertIn('<th>Действия</th><th>Состояние</th>', table)
        self.assertNotIn('rule-section', table)
        self.assertEqual(re.findall(r'<div class="rule-order"><span>(\d+)</span>', table), ['1', '2', '3', '4', '5'])
        self.assertLess(table.index('Imported &lt;rule&gt;'), table.index('Правило 2'))
        self.assertLess(table.index('Native rule'), table.index('Imported &lt;rule&gt;'))
        self.assertLess(table.index('Native after'), table.index('Imported &lt;rule&gt;'))
        self.assertNotIn('github', table)
        self.assertNotIn('NEW-KIND', table)
        self.assertNotIn('42424', table)
        self.assertLess(table.index('Native after'), table.index('Маршрут профиля, если правила не совпали'))
        self.assertIn('id="configured-native-rules"', table)
        self.assertIn('name="order_before" value="[&quot;ordinary&quot;, &quot;second&quot;]"', page)
        self.assertIn('getElementById("configured-native-rules")', page)
        self.assertIn('Действующий сценарий до применения черновика', leaving)
        self.assertIn('Правила сценария из черновика', leaving)
        self.assertIn('id="configured-native-rules"', leaving)
        self.assertNotIn('class="profile-rule-fallback"', leaving)
        found_table = found.split('<table class="configured-services">', 1)[1].split('</table>', 1)[0]
        self.assertIn('Найти в общих правилах', found)
        self.assertEqual(re.findall(r'<div class="rule-order"><span>(\d+)</span>', found_table), ['1'])
        self.assertNotIn("github", found_table)
        self.assertNotIn('class="profile-rule-fallback"', found_table)

    def test_ordinary_scenario_rows_are_read_only_after_shared_rules(self):
        settings = {"main_proxy": "DIRECT", "quick_scenario": "scenario-1", "services_enabled": True,
                    "scenario_profiles": {"scenario-1": {"name": "Office", "base": "custom"}}}
        shared = {"id": "shared", "name": "Shared rule", "target": "DIRECT", "domains": ["shared.test"]}
        owned = {"id": "owned", "name": "Office rule", "quick_scenario": "scenario-1", "target": "DIRECT",
                 "domains": ["office.test"], "enabled": False}
        token = ui_i18n.LANGUAGE.set("ru")
        try:
            with patch("routing_panel.read_settings", return_value=settings), \
                    patch.object(service_routes_panel, "read_services", return_value=[owned, shared]), \
                    patch("vpn_balancers.route_labels", return_value={}):
                page = service_routes_panel.render_services({}, ["DIRECT"])
        finally:
            ui_i18n.LANGUAGE.reset(token)

        table = page.split('<table class="configured-services">', 1)[1].split('</table>', 1)[0]
        self.assertLess(table.index('data-rule-id="shared"'), table.index('data-rule-id="owned"'))
        shared_row, owned_row = table.split('data-rule-id="shared"', 1)[1].split('data-rule-id="owned"', 1)
        self.assertLess(shared_row.index('value="service_delete"'), shared_row.index('value="service_toggle"'))
        self.assertIn('tab=scenarios&amp;edit=scenario-1&amp;service_id=owned', owned_row)
        self.assertIn('tab=scenarios&amp;edit=scenario-1"', owned_row)
        self.assertIn('>Office</a>', owned_row)
        self.assertIn('<td>—</td><td><span class="state-toggle state-off">Отключено</span></td>', owned_row)
        self.assertNotIn('<form', owned_row)

    def test_profile_editor_preserves_rules_or_dns_as_return_tab(self):
        for tab in ("services", "dns"):
            with self.subTest(tab=tab):
                self.assertIn(f"return_tab={tab}", editor_url("profile", return_tab=tab))
                self.assertIn(f'href="/?tab={tab}"', render("profile", None, return_tab=tab))
        self.assertIn("return_tab=scenarios", editor_url("profile", return_to_scenarios=True))
