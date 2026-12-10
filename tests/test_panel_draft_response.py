import sys
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Event
from unittest.mock import Mock, patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import configuration_draft
import manage_ru_blocked


class PanelDraftResponseTests(unittest.TestCase):
    def test_rules_follow_reading_context_when_switching_profile_in_draft(self):
        handler = object.__new__(manage_ru_blocked.Handler)
        node = {"proxy": {"name": "provider"}, "provider_profile": {"proxies": {}},
                "provider_scenario": {"name": "Subscription"}, "subscription": "sub"}
        db = {"nodes": [node], "subscriptions": {"sub": {"name": "Example"}}}
        profile_route, ordinary_route = "CHANNEL-provider", "DIRECT"
        state = {"name": "Subscription"}
        settings = {ordinary_route: {"main_proxy": profile_route},
                    profile_route: {"main_proxy": profile_route, "subscription_scenario": "subscription:provider"}}
        for selected, active in ((profile_route, profile_route), (profile_route, ordinary_route),
                                 (ordinary_route, profile_route), (ordinary_route, ordinary_route)):
            with (
                self.subTest(selected=selected, active=active),
                patch.object(configuration_draft, "load", return_value={"files": {}, "revision": 1}),
                patch("routing_panel.read_settings", side_effect=lambda:
                      settings[selected if configuration_draft.VIEW.get() is not None else active]),
                patch("proxy_manager.read", return_value=db),
                patch("vpn_provider_scenario.editor_state", return_value=state) as editor_state,
                configuration_draft.preview(),
            ):
                context = handler._profile_rules_context()
                if profile_route in (selected, active):
                    self.assertEqual(context, {
                        "channel": "provider", "state": state, "applied": active == profile_route,
                        "active_name": None, "leaving": selected == ordinary_route,
                    })
                    editor_state.assert_called_once_with(node, subscription_name="Example", include_draft=True)
                else:
                    self.assertIsNone(context)
                    editor_state.assert_not_called()

    def test_slow_rules_response_does_not_block_configuration_status(self):
        writing, release, status_read = Event(), Event(), Event()
        manifest = {"files": {"routing-settings.json": {"file": "data-route"}}, "revision": 17}

        rules = object.__new__(manage_ru_blocked.Handler)
        rules.path, rules.headers = "/?tab=services", {}
        rules.send_response = Mock()
        rules.send_header = Mock()
        rules.end_headers = Mock()
        rules.wfile = Mock()

        status = object.__new__(manage_ru_blocked.Handler)
        status.path, status.headers = "/api/configuration/status", {}
        status.send_json = Mock(side_effect=lambda *_: status_read.set())

        def render(*_args, **_kwargs):
            self.assertIs(configuration_draft.VIEW.get(), manifest)
            return "<html><head><title>Rules</title></head><body>Rules list</body></html>"

        def write(_data):
            writing.set()
            if not release.wait(5):
                raise TimeoutError("Test did not release HTML response")

        rules.wfile.write.side_effect = write
        with (
            patch.object(configuration_draft, "load", return_value=manifest),
            patch.object(manage_ru_blocked, "route_targets", return_value=["SELECTOR", "DIRECT"]),
            patch.object(manage_ru_blocked, "render_services", side_effect=render),
            patch.object(manage_ru_blocked, "decorate_page", side_effect=lambda body, *_args, **_kwargs: body),
            ThreadPoolExecutor(max_workers=2) as requests,
        ):
            response = requests.submit(rules.do_GET)
            try:
                self.assertTrue(writing.wait(5), "Rules request did not reach HTML socket write")
                status_response = requests.submit(status.do_GET)
                self.assertTrue(status_read.wait(2), "Configuration status waited for HTML socket write")
                status_response.result(timeout=5)
                self.assertFalse(response.done())
            finally:
                release.set()
            response.result(timeout=5)

        status.send_json.assert_called_once_with({
            "ok": True, "pending": True, "revision": 17, "sections": ["routing-settings.json"],
        })
        rules.send_response.assert_called_once_with(200)
        rules.wfile.write.assert_called_once()
        body = rules.wfile.write.call_args.args[0]
        self.assertIn(b"Rules list", body)
        self.assertIn(b'"revision": 17', body)
        rules.send_header.assert_any_call("Content-Length", str(len(body)))
