import sys
import tempfile
import unittest
from collections import deque
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Event
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import action_queue
import dashboard
import panel_events


class PanelEventsTests(unittest.TestCase):
    def test_queue_notifies_after_changes_are_visible_to_other_connections(self):
        observed = []
        with tempfile.TemporaryDirectory() as work:
            queue = action_queue.ActionQueue(
                Path(work) / "actions.sqlite", lambda payload: None, start=False
            )
            with patch.object(action_queue.CHANGES, "publish",
                              side_effect=lambda topic: observed.append((topic, queue.status()))):
                job = queue.submit(action_queue.LABELS["quick_scenario"], {"body": "action=quick_scenario"})
                queue.cancel_scenario(job)
        self.assertEqual([(topic, state["queued"], state["jobs"][0]["status"])
                          for topic, state in observed],
                         [("queue", 1, "queued"), ("queue", 0, "failed")])

    def test_catalog_check_joins_existing_job_and_leaves_mutation_queue_free(self):
        checking, release, checked, applied = Event(), Event(), Event(), Event()

        def catalog(*, refresh):
            self.assertTrue(refresh)
            checking.set()
            if not release.wait(5):
                raise TimeoutError("test catalog")
            return {"errors": {}}

        with tempfile.TemporaryDirectory() as work:
            queue = action_queue.ActionQueue(
                Path(work) / "actions.sqlite", lambda payload: applied.set()
            )

            def observe(topic):
                job = queue.catalog_check()
                if topic == "queue" and job and job["status"] in {"done", "failed"}:
                    checked.set()

            with patch("component_versions.catalog", side_effect=catalog) as refresh, \
                    patch.object(action_queue.CHANGES, "publish", side_effect=observe):
                try:
                    job = queue.submit_catalog_check()
                    self.assertTrue(checking.wait(5))
                    self.assertEqual(queue.submit_catalog_check(), job)
                    self.assertEqual(queue.status()["catalog_check"]["status"], "running")
                    self.assertEqual(queue.status()["running"], 0)
                    queue.submit(action_queue.LABELS["dns_flush"], {"body": "action=dns_flush"})
                    self.assertTrue(applied.wait(5))
                    self.assertFalse(checked.is_set())
                finally:
                    release.set()
                    self.assertTrue(checked.wait(5))
                    queue.close()
                refresh.assert_called_once_with(refresh=True)
                self.assertEqual(queue.catalog_check()["status"], "done")

    def test_dashboard_delta_excludes_points_already_sent(self):
        with patch.multiple(dashboard, TRAFFIC=deque([(80, {"": (2, 1)}), (95, {"": (4, 2)})]),
                            RESOURCES=deque([[85, 10, 100, 200], [90, 12, 150, 200]])), \
                patch.object(dashboard.time, "time", return_value=100), \
                patch.object(dashboard, "subscription_counters", return_value=[]):
            payload = dashboard.snapshot(15, [""], after={"traffic": 80, "resources": 85})
        self.assertEqual(payload["traffic"], [(95, [(4, 2)])])
        self.assertEqual(payload["resources"], [[90, 12, 150, 200]])

    def test_manual_vpn_probe_joins_measurement_already_in_progress(self):
        measuring = Event()
        joined = Event()
        release = Event()
        calls = []

        def delay(name):
            calls.append(name)
            measuring.set()
            if not release.wait(5):
                raise TimeoutError("test probe")
            return 25

        health = panel_events.VpnHealth(lambda: ["test"], delay)
        with ThreadPoolExecutor(max_workers=2) as probes, ThreadPoolExecutor(max_workers=1) as callers:
            refresh = callers.submit(health.refresh, probes)
            try:
                self.assertTrue(measuring.wait(5))
                with health.lock:
                    pending = health.inflight["test"]
                resolve = pending.result

                def join():
                    joined.set()
                    return resolve(timeout=5)

                with patch.object(pending, "result", side_effect=join):
                    manual = probes.submit(health.measure, "test")
                    self.assertTrue(joined.wait(5))
                    release.set()
                    self.assertEqual(manual.result(timeout=5), 25)
                refresh.result(timeout=5)
            finally:
                release.set()
        self.assertEqual(calls, ["test"])
        self.assertEqual(health.snapshot(), {"test": 25})
