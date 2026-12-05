import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

from connection_template import Options, read_options, run, save_options


class ConnectionTemplateTest(unittest.TestCase):
    address = "https://example.net/generate_204"
    channel = "vpn-a"

    def test_finishes_on_first_success(self):
        probe = Mock(side_effect=[TimeoutError(), 28, AssertionError("unexpected retry")])
        with patch("connection_template.read_options", return_value=Options(3, 2)):
            self.assertEqual(run(self.address, self.channel, probe=probe), {"success": True, "time_ms": 28})
        expected = call(self.channel, url=self.address, timeout_ms=3000, expected="200/204", channel_only=True)
        self.assertEqual(probe.call_args_list, [expected, expected])

    def test_returns_minus_one_after_initial_attempt_and_retries(self):
        probe = Mock(side_effect=[TimeoutError(), ValueError(), -1])
        with patch("connection_template.read_options", return_value=Options(5, 2)):
            self.assertEqual(run(self.address, self.channel, probe=probe), {"success": False, "time_ms": -1})
        self.assertEqual(probe.call_count, 3)

    def test_accepts_no_retries(self):
        probe = Mock(side_effect=TimeoutError())
        with patch("connection_template.read_options", return_value=Options(1, 0)):
            self.assertEqual(run(self.address, self.channel, probe=probe), {"success": False, "time_ms": -1})
        probe.assert_called_once()

    def test_fails_without_issuing_a_probe_for_invalid_task_inputs(self):
        probe = Mock()
        for address, channel in [("file:///etc/mihomo", self.channel), (self.address, "")]:
            with self.subTest(address=address, channel=channel):
                self.assertEqual(run(address, channel, probe=probe), {"success": False, "time_ms": -1})
        probe.assert_not_called()

    def test_validates_template_options(self):
        values = {"timeout_seconds": 5, "retries": 2}
        for field, value in [("timeout_seconds", 0), ("timeout_seconds", 33),
                             ("timeout_seconds", True), ("retries", -1)]:
            with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                Options.parse({**values, field: value})

    def test_saves_only_timeout_and_retries_and_reads_them_back(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "connection-template.json"
            with patch("connection_template.SETTINGS", path), patch("connection_template.write", Path.write_bytes):
                self.assertEqual(read_options(), Options())
                save_options({"timeout_seconds": "3", "retries": "2", "address": self.address, "channel": self.channel})
                self.assertEqual(json.loads(path.read_bytes()), {"timeout_seconds": 3, "retries": 2})
                self.assertEqual(read_options(), Options(3, 2))

    def test_requires_mihomo_to_confirm_the_status_for_this_url(self):
        from manage_ru_blocked import check_proxy_delay

        url = self.address + "#uvpnc-connection-check"
        for alive, recorded, expected in [(False, 0, -1), (True, 28, 28)]:
            probe = {"delay": 28}
            proxy = {"extra": {url: {"alive": alive, "history": [{"delay": recorded}]}}}
            responses = [io.BytesIO(json.dumps(value).encode()) for value in (probe, proxy)]
            with (self.subTest(alive=alive), patch("connection_template.read_options", return_value=Options(3, 0)),
                  patch("manage_ru_blocked.urlopen", side_effect=responses) as http):
                self.assertEqual(run(self.address, self.channel, probe=check_proxy_delay),
                                 {"success": alive, "time_ms": expected})
                self.assertIn("expected=200%2F204", http.call_args_list[0].args[0])
                self.assertIn("timeout=3000", http.call_args_list[0].args[0])
                self.assertIn("%23uvpnc-connection-check", http.call_args_list[0].args[0])
                self.assertTrue(http.call_args_list[1].args[0].endswith("/proxies/CHANNEL-vpn-a"))
