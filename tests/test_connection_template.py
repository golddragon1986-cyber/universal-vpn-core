import io
import json
import sys
import unittest
from pathlib import Path
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

from connection_template import run


class ConnectionTemplateTest(unittest.TestCase):
    address = "https://example.net/generate_204"
    channel = "vpn-a"

    def test_finishes_on_first_success(self):
        probe = Mock(side_effect=[TimeoutError(), 28, AssertionError("unexpected retry")])
        self.assertEqual(run(self.address, self.channel, timeout_seconds=3, retries=2, probe=probe),
                         {"success": True, "time_ms": 28})
        expected = call(self.channel, url=self.address, timeout_ms=3000, expected="200/204", channel_only=True)
        self.assertEqual(probe.call_args_list, [expected, expected])

    def test_returns_minus_one_after_initial_attempt_and_retries(self):
        probe = Mock(side_effect=[TimeoutError(), ValueError(), -1])
        self.assertEqual(run(self.address, self.channel, timeout_seconds=5, retries=2, probe=probe),
                         {"success": False, "time_ms": -1})
        self.assertEqual(probe.call_count, 3)

    def test_accepts_no_retries(self):
        probe = Mock(side_effect=TimeoutError())
        self.assertEqual(run(self.address, self.channel, timeout_seconds=1, retries=0, probe=probe),
                         {"success": False, "time_ms": -1})
        probe.assert_called_once()

    def test_fails_without_issuing_a_probe_for_invalid_task_inputs(self):
        probe = Mock()
        for address, channel in [("file:///etc/mihomo", self.channel), (self.address, "")]:
            with self.subTest(address=address, channel=channel):
                self.assertEqual(run(address, channel, timeout_seconds=5, retries=2, probe=probe),
                                 {"success": False, "time_ms": -1})
        probe.assert_not_called()

    def test_rejects_invalid_task_constants_without_a_probe(self):
        probe = Mock()
        for timeout, retries in [(0, 2), (33, 2), (True, 2), (5, -1)]:
            with self.subTest(timeout=timeout, retries=retries):
                self.assertEqual(run(self.address, self.channel, timeout_seconds=timeout, retries=retries, probe=probe),
                                 {"success": False, "time_ms": -1})
        probe.assert_not_called()

    def test_requires_mihomo_to_confirm_the_status_for_this_url(self):
        from manage_ru_blocked import check_proxy_delay

        url = self.address + "#uvpnc-connection-check"
        for alive, recorded, expected in [(False, 0, -1), (True, 28, 28)]:
            probe = {"delay": 28}
            proxy = {"extra": {url: {"alive": alive, "history": [{"delay": recorded}]}}}
            responses = [io.BytesIO(json.dumps(value).encode()) for value in (probe, proxy)]
            with self.subTest(alive=alive), patch("manage_ru_blocked.urlopen", side_effect=responses) as http:
                self.assertEqual(run(self.address, self.channel, timeout_seconds=3, retries=0, probe=check_proxy_delay),
                                 {"success": alive, "time_ms": expected})
                self.assertIn("expected=200%2F204", http.call_args_list[0].args[0])
                self.assertIn("timeout=3000", http.call_args_list[0].args[0])
                self.assertIn("%23uvpnc-connection-check", http.call_args_list[0].args[0])
                self.assertTrue(http.call_args_list[1].args[0].endswith("/proxies/CHANNEL-vpn-a"))
