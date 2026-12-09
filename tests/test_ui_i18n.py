import sys
import unittest
from pathlib import Path


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import action_log
import scenario_panel
from ui_i18n import LANGUAGE, message, text


class TranslationTests(unittest.TestCase):
    def test_queue_and_editor_labels_use_the_selected_language(self):
        subject, change = action_log.describe({
            "path": "/action", "body": "action=subscription_scenario_save",
        })
        for language, expected_subject, expected_change, edit_label in (
            ("ru", "VPN-подписки", "Изменение сценария профиля", "Редактировать"),
            ("en", "VPN subscriptions", "Change profile scenario", "Edit"),
        ):
            token = LANGUAGE.set(language)
            try:
                self.assertEqual(message(subject), expected_subject)
                self.assertEqual(message(change + " «Редактировать»"), expected_change + " «Редактировать»")
                self.assertEqual(text("Редактировать"), edit_label)
            finally:
                LANGUAGE.reset(token)

    def test_english_scenario_list_preserves_subscription_and_scenario_names(self):
        settings = {"scenario_profiles": {"scenario-1": {"name": "Редактировать"}}}
        node = {
            "proxy": {"name": "profile"},
            "subscription": "feed",
            "provider_profile": {"proxies": {}, "default_target": "DIRECT", "rules": []},
            "provider_scenario": {"name": "Редактировать"},
        }
        db = {"subscriptions": {"feed": {"name": "Изменение настроек подписки"}}, "nodes": [node]}
        token = LANGUAGE.set("en")
        try:
            page = scenario_panel.render_subscription_rows("subscription:profile", None, db)
            self.assertIn(">Редактировать</a>", page)
            self.assertIn(">Subscription · Изменение настроек подписки</small>", page)
            self.assertEqual(scenario_panel.scenario_name(settings, "scenario-1"), "Редактировать")
        finally:
            LANGUAGE.reset(token)
