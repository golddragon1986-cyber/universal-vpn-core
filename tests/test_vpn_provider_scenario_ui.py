import json
from pathlib import Path
import re
import sys
import unittest


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import ui_i18n
from vpn_profile_config import POOL
from vpn_provider_scenario_ui import editor_url, render, with_primary_rules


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
        native = ('<!doctype html><html><div class="panel"><div class="configured-services-header">'
                  '<h2>Правила</h2></div><table><tr><td>Native rule</td></tr></table></div></html>')
        profile = {
            "name": "Subscription <auto>",
            "targets": [{"id": POOL, "label": "planvpn - Auto"}, {"id": "DIRECT", "label": "DIRECT"}],
            "rules": [
                {"conditions": {"kind": "GEOSITE", "value": "github", "no_resolve": False},
                 "target": POOL, "enabled": True},
                {"match": "NEW-KIND,<tag>", "target": "DIRECT", "enabled": False},
            ],
            "fallback": "DIRECT",
        }
        language = ui_i18n.LANGUAGE.set("ru")
        try:
            page = with_primary_rules(native, 'auto"channel', profile, applied=False, active_name="Other <profile>")
            leaving = with_primary_rules(native, "auto", profile, leaving=True)
        finally:
            ui_i18n.LANGUAGE.reset(language)

        self.assertIn('Subscription &lt;auto&gt;', page)
        self.assertIn('Other &lt;profile&gt;', page)
        self.assertIn('из черновика вступят в силу после применения', page)
        self.assertIn('data-service-condition-summary=', page)
        self.assertIn('data-scenario-editor aria-haspopup="dialog"', page)
        self.assertIn('profile_scenario=auto%22channel', page)
        self.assertIn('return_tab=services', page)
        self.assertIn('<code>NEW-KIND,&lt;tag&gt;</code></td><td>DIRECT (TRANSIT)</td><td>Отключено</td>', page)
        self.assertNotIn('id="provider-scenario-form"', page)
        self.assertLess(page.index('value&quot;: &quot;github'), page.index('NEW-KIND'))
        self.assertLess(page.index('NEW-KIND'), page.index('Native rule'))
        self.assertLess(page.index('Native rule'), page.index('Маршрут профиля, если правила не совпали'))
        self.assertIn('Действующий сценарий до применения черновика', leaving)
        self.assertIn('Правила сценария из черновика', leaving)
        self.assertLess(leaving.index('Маршрут профиля, если правила не совпали'), leaving.index('Native rule'))

    def test_profile_editor_preserves_rules_or_dns_as_return_tab(self):
        for tab in ("services", "dns"):
            with self.subTest(tab=tab):
                self.assertIn(f"return_tab={tab}", editor_url("profile", return_tab=tab))
                self.assertIn(f'href="/?tab={tab}"', render("profile", None, return_tab=tab))
        self.assertIn("return_tab=scenarios", editor_url("profile", return_to_scenarios=True))
