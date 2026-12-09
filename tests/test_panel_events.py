import sys
import tempfile
import unittest
from collections import deque
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Event
from unittest.mock import Mock, patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import action_queue
import dashboard
import manage_ru_blocked
import panel_events
import proxy_manager
from ui_i18n import LANGUAGE


class PanelEventsTests(unittest.TestCase):
    def test_vpn_health_labels_preserve_names_and_keep_probe_ids(self):
        db = {
            "subscriptions": {"feed": {"provider_profiles": [
                {"route": "profile-draft", "name": "🇳🇱 Provider pool"},
                {"route": "profile-direct", "name": "🇸🇪 Sweden"},
            ]}},
            "nodes": [
                {"proxy": {"name": "feed-FL"}, "subscription": "feed", "source_label": "🇫🇮 FL"},
                {"proxy": {"name": "profile-draft"}, "subscription": "feed", "provider_profile_key": "draft",
                 "source_label": "🇳🇱 Initial name", "provider_scenario": {"name": "Редактировать & VPN"}},
                {"proxy": {"name": "profile-direct"}, "subscription": "feed", "provider_profile_key": "direct"},
                {"proxy": {"name": "local"}, "source_label": "Not the name of the manual connection"},
                {"proxy": {"name": "unused"}, "subscription": "feed", "source_label": "Unused"},
            ],
        }
        delays = {"DIRECT": 10, "feed-FL": 20, "profile-draft": -1, "profile-direct": 35, "local": 25, "unknown": 15}
        expected = {"delays": delays, "labels": {
            "feed-FL": "FL", "profile-draft": "Редактировать & VPN", "profile-direct": "Sweden", "local": "local",
        }}
        with patch.object(proxy_manager, "read", return_value=db), \
                patch.object(manage_ru_blocked.SCHEDULER, "vpn_health", return_value=delays), \
                patch.object(manage_ru_blocked, "QUEUE", Mock()), \
                patch.object(manage_ru_blocked, "send_stream") as stream:
            for path, formatted in (("/api/vpn-health", delays), ("/api/vpn-health?labels=1", expected),
                                    ("/api/panel-events", delays),
                                    ("/api/panel-events?vpn_labels=1", expected)):
                with self.subTest(path=path):
                    handler = manage_ru_blocked.Handler.__new__(manage_ru_blocked.Handler)
                    handler.path = path
                    handler.headers = {}
                    handler.send_json = Mock()
                    token = LANGUAGE.set("en")
                    try:
                        handler.do_GET()
                    finally:
                        LANGUAGE.reset(token)
                    if path.startswith("/api/panel-events"):
                        self.assertEqual(stream.call_args.args[1]["vpn"](), formatted)
                    else:
                        handler.send_json.assert_called_once_with(formatted)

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

        health = panel_events.VpnProbe(delay)
        with ThreadPoolExecutor(max_workers=2) as probes:
            first = probes.submit(health.measure, "test")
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
                self.assertEqual(first.result(timeout=5), 25)
            finally:
                release.set()
        self.assertEqual(calls, ["test"])
