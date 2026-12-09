from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager, nullcontext
from pathlib import Path
import socket
import sys
from threading import Event
import unittest
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import quick_speed


class QuickSpeedCancellationTests(unittest.TestCase):
    def test_only_the_matching_token_stops_a_live_download_and_releases_the_run(self):
        reading = Event()
        released = Event()
        first = "a" * 32
        second = "b" * 32
        completed = {"mbps": 12.5, "opened": 1, "completed": 1, "retries": 0, "errors": []}
        receiver, sender = socket.socketpair()
        measure_pass = quick_speed.measure_pass

        class Response:
            def __enter__(self):
                return self

            def __exit__(self, *_error):
                self.close()

            def read1(self, size):
                reading.set()
                return receiver.recv(size)

            def close(self):
                pass

        def prepare(_port, _tls, measurement):
            measurement.register(receiver)
            return (receiver, Response()), []

        def passes(port, streams, tls, *, measurement):
            if not pass_attempts:
                pass_attempts.append(streams)
                return completed
            return measure_pass(port, streams, tls, measurement=measurement)

        pass_attempts = []

        @contextmanager
        def listener(*_args, **_kwargs):
            try:
                yield None
            finally:
                released.set()

        with (
            receiver,
            sender,
            ThreadPoolExecutor(max_workers=1) as calls,
            patch("configuration_draft.preview", return_value=nullcontext()),
            patch("provider_priority.profile_for_route", return_value=None),
            patch("routing_panel.global_info", return_value={"all": ["DIRECT"]}),
            patch("routing_panel.read_settings", return_value={"main_proxy": "DIRECT"}),
            patch.object(quick_speed, "listener", side_effect=listener),
            patch.object(quick_speed, "prepare_download", side_effect=prepare) as downloads,
            patch.object(quick_speed, "measure_pass", side_effect=passes),
        ):
            result = calls.submit(quick_speed.measure, "DIRECT", run_id=first)
            try:
                self.assertTrue(reading.wait(3))
                self.assertFalse(quick_speed.stop(second))
                with self.assertRaises(ValueError):
                    quick_speed.measure("DIRECT", run_id=second)
                self.assertFalse(result.done())
                self.assertTrue(quick_speed.stop(first))
                self.assertEqual(result.result(timeout=1.5), {
                    "route": "DIRECT", "results": [{"streams": 1, "passes": [completed]}], "canceled": True,
                })
                self.assertTrue(released.is_set())
                self.assertFalse(quick_speed.stop(first))
                self.assertEqual(receiver.fileno(), -1)
                downloads.assert_called_once()
            finally:
                quick_speed.stop(first)

    def test_selected_measures_only_the_main_route_in_the_wizard_draft(self):
        routes = ["DIRECT", "TRANSIT", "CHANNEL-other", "CHANNEL-selected", "BAL-example", "LOADBALANCE"]
        for selected in routes:
            with (
                self.subTest(selected=selected),
                patch("configuration_draft.preview", return_value=nullcontext()),
                patch("provider_priority.profile_for_route", return_value=None) as profile,
                patch("routing_panel.global_info", return_value={"all": routes}),
                patch("routing_panel.read_settings", return_value={"main_proxy": selected}),
                patch.object(quick_speed, "listener", return_value=nullcontext(1234)) as listener,
                patch.object(quick_speed, "measure_pass", return_value={"mbps": 10}) as sample,
            ):
                result = quick_speed.measure("selected")
                listener.assert_called_once_with(selected, None, node_dns=None)
                profile.assert_called_once_with(selected)
                self.assertEqual(result["route"], selected)
                self.assertEqual([len(group["passes"]) for group in result["results"]], [2, 2])
                self.assertEqual(sample.call_count, 4)

    def test_missing_or_malformed_stop_token_is_rejected(self):
        for token in (None, "", "wrong", "@" * 32):
            with self.subTest(token=token), self.assertRaises(ValueError):
                quick_speed.stop(token)
