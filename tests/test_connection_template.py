import io
import json
import sys
import unittest
from pathlib import Path
from threading import Barrier, Lock
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

from connection_template import DIRECT_CONNECTION, run, run_group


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

    def test_checks_a_managed_connection_outside_the_load_balancer(self):
        from manage_ru_blocked import check_proxy_delay

        url = self.address + "#uvpnc-connection-check"
        proxy = {"extra": {url: {"alive": True, "history": [{"delay": 28}]}}}
        responses = [io.BytesIO(json.dumps(value).encode()) for value in ({"delay": 28}, proxy)]
        db = {"nodes": [{"proxy": {"name": self.channel}, "balance": False}]}
        with patch("manage_ru_blocked.get_proxy_nodes", return_value=[]), patch("proxy_manager.read", return_value=db), \
                patch("manage_ru_blocked.urlopen", side_effect=responses) as http:
            result = run_group(self.address, [self.channel], [], timeout_seconds=3, retries=0,
                               max_parallel=1, db=db, probe=check_proxy_delay)
        self.assertEqual(result["results"], {self.channel: {"success": True, "time_ms": 28}})
        self.assertIn("/providers/proxies/USER-MANAGED/vpn-a/healthcheck?", http.call_args_list[0].args[0])

    def test_checks_direct_through_the_builtin_proxy(self):
        from manage_ru_blocked import check_proxy_delay

        url = self.address + "#uvpnc-connection-check"
        proxy = {"extra": {url: {"alive": True, "history": [{"delay": 28}]}}}
        responses = [io.BytesIO(json.dumps(value).encode()) for value in ({"delay": 28}, proxy)]
        with patch("manage_ru_blocked.urlopen", side_effect=responses) as http:
            result = run_group(self.address, [DIRECT_CONNECTION], [], timeout_seconds=3, retries=0,
                               max_parallel=1, db={"nodes": []}, probe=check_proxy_delay, connection_status="active")
        self.assertEqual(result["results"], {DIRECT_CONNECTION: {"success": True, "time_ms": 28}})
        self.assertIn("/proxies/DIRECT/delay?", http.call_args_list[0].args[0])
        self.assertTrue(http.call_args_list[1].args[0].endswith("/proxies/DIRECT"))

    def test_resolves_subscription_members_deduplicates_and_limits_concurrency(self):
        names = ["vpn-a", "vpn-b", "vpn-c"]
        nodes = [{"subscription": "sub", "proxy": {"name": name}, "balance": False} for name in names]
        nodes.append({"subscription": "sub", "proxy": {"name": "removed"}, "stale": True})
        started = Barrier(2, timeout=5)
        lock = Lock()
        calls = []

        def probe(name, *, channel_only, **kwargs):
            self.assertFalse(channel_only)
            with lock:
                calls.append(name)
                attempt = calls.count(name)
            if attempt == 1 and name in names[:2]:
                started.wait()
                with lock:
                    self.assertNotIn("vpn-c", calls)
                started.wait()
            return {"vpn-a": 45, "vpn-b": 15, "vpn-c": -1}[name]

        result = run_group(self.address, ["vpn-a", "vpn-a"], ["sub", "missing"], timeout_seconds=3,
                           retries=1, max_parallel=2, db={"nodes": nodes}, probe=probe)
        self.assertCountEqual(calls, ["vpn-a", "vpn-b", "vpn-c", "vpn-c"])
        self.assertEqual(result, {"success": True, "time_ms": 15, "successful_count": 2, "failed_count": 1,
                                  "empty_subscriptions_count": 1, "results": {
                                      "vpn-a": {"success": True, "time_ms": 45},
                                      "vpn-b": {"success": True, "time_ms": 15},
                                      "vpn-c": {"success": False, "time_ms": -1}}})

    def test_selects_all_connections_using_runtime_and_managed_status(self):
        db = {"nodes": [
            {"proxy": {"name": "active"}, "balance": True},
            {"proxy": {"name": "inactive"}, "balance": False},
            {"proxy": {"name": "overridden"}, "balance": False},
        ], "balance_overrides": {"overridden": True, "runtime-off": False}}
        probe = Mock(return_value=20)
        expected = {
            "all": {DIRECT_CONNECTION, "active", "inactive", "overridden", "runtime-on", "runtime-off"},
            "active": {DIRECT_CONNECTION, "active", "overridden", "runtime-on"},
            "inactive": {"inactive", "runtime-off"},
        }
        for status, names in expected.items():
            with self.subTest(status=status):
                result = run_group(self.address, ["deleted"], [], timeout_seconds=3, retries=0,
                                   max_parallel=1, db=db, probe=probe, all_connections=True,
                                   connection_status=status, runtime_channels=["runtime-on", "runtime-off", "inactive"])
                self.assertEqual(set(result["results"]), names)

    def test_filters_explicit_selection_and_subscription_members_at_each_run(self):
        db = {"nodes": [
            {"proxy": {"name": "explicit"}, "balance": False},
            {"proxy": {"name": "member"}, "balance": True, "subscription": "sub"},
            {"proxy": {"name": "unselected"}},
        ], "balance_overrides": {}}
        probe = Mock(return_value=20)
        for toggle, expected in [(False, {"member"}), (True, {"explicit", "member"})]:
            db["balance_overrides"]["explicit"] = toggle
            result = run_group(self.address, ["explicit"], ["sub"], timeout_seconds=3, retries=0,
                               max_parallel=1, db=db, probe=probe, connection_status="active")
            self.assertEqual(set(result["results"]), expected)
            self.assertEqual(result["empty_subscriptions_count"], 0)
