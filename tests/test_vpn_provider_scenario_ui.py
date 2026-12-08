import json
from pathlib import Path
import re
import sys
import unittest


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import ui_i18n
from vpn_profile_config import POOL
from vpn_provider_scenario_ui import render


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
