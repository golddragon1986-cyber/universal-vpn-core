import io
import json
import sys
import unittest
from pathlib import Path
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

from connection_template import Parameters, run_cycle


class ConnectionTemplateTest(unittest.TestCase):
    settings = Parameters("https://example.net/generate_204", "vpn-a", 60, 2)

    def test_finishes_on_first_success(self):
        probe = Mock(side_effect=[TimeoutError(), 28, AssertionError("unexpected retry")])
        self.assertEqual(run_cycle(self.settings, probe, lambda: False), 28)
        expected = call("vpn-a", url=self.settings.address, expected="200/204", channel_only=True)
        self.assertEqual(probe.call_args_list, [expected, expected])

    def test_returns_minus_one_after_initial_attempt_and_retries(self):
        probe = Mock(side_effect=[TimeoutError(), ValueError(), -1])
        self.assertEqual(run_cycle(self.settings, probe, lambda: False), -1)
        self.assertEqual(probe.call_count, 3)

    def test_can_stop_between_attempts(self):
        probe = Mock(side_effect=TimeoutError())
        self.assertIsNone(run_cycle(self.settings, probe, Mock(side_effect=[False, True])))
        probe.assert_called_once()

    def test_accepts_no_retries(self):
        settings = Parameters.parse({"address": self.settings.address, "channel": "vpn-a",
                                     "interval": 1, "retries": 0}, ["vpn-a"])
        probe = Mock(side_effect=TimeoutError())
        self.assertEqual(run_cycle(settings, probe, lambda: False), -1)
        probe.assert_called_once()

    def test_rejects_unknown_channel_and_invalid_fields(self):
        values = {"address": self.settings.address, "channel": "vpn-a", "interval": 60, "retries": 2}
        for field, value in [("address", "file:///etc/mihomo"), ("channel", "DIRECT"),
                             ("interval", 0), ("interval", True), ("retries", -1)]:
            with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                Parameters.parse({**values, field: value}, ["vpn-a"])

    def test_requires_mihomo_to_confirm_the_status_for_this_url(self):
        from manage_ru_blocked import check_proxy_delay

        url = self.settings.address + "#uvpnc-connection-check"
        for alive, recorded, expected in [(False, 0, -1), (True, 28, 28)]:
            probe = {"delay": 28}
            proxy = {"extra": {url: {"alive": alive, "history": [{"delay": recorded}]}}}
            responses = [io.BytesIO(json.dumps(value).encode()) for value in (probe, proxy)]
            settings = Parameters(self.settings.address, "vpn-a", 60, 0)
            with self.subTest(alive=alive), patch("manage_ru_blocked.urlopen", side_effect=responses) as http:
                self.assertEqual(run_cycle(settings, check_proxy_delay, lambda: False), expected)
                self.assertIn("expected=200%2F204", http.call_args_list[0].args[0])
                self.assertIn("%23uvpnc-connection-check", http.call_args_list[0].args[0])
                self.assertTrue(http.call_args_list[1].args[0].endswith("/proxies/CHANNEL-vpn-a"))
