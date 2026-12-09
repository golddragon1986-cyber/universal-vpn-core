"""Subscription metadata refreshes only while one of its nodes is enabled."""

import sys
import threading
import unittest
from datetime import datetime, timezone
from pathlib import Path
from unittest.mock import patch

source = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(source))

import subscription_automation as automation
from dashboard import subscription_counters


class StopOnce:
    stopped = False

    def is_set(self):
        return self.stopped

    def wait(self, _seconds):
        self.stopped = True


class SubscriptionInfoScheduleTests(unittest.TestCase):
    def test_dashboard_exposes_only_usage_and_expiry_metadata(self):
        subscriptions = {
            "limited": {"name": "Limited", "url": "https://example.test/private",
                        "usage": {"upload": 20, "download": 60, "total": 50, "expire": 1800000000}},
            "unlimited": {"name": "Unlimited", "usage": {"upload": 10, "download": 20, "total": 0, "expire": 0}},
            "unknown": {"name": "Unknown", "usage": None},
        }
        with patch.object(automation.manager, "read", return_value={"subscriptions": subscriptions}):
            self.assertEqual(subscription_counters(), [
                {"name": "Limited", "used": 80, "remaining": 0, "unlimited": False, "expires": 1800000000},
                {"name": "Unlimited", "used": 30, "remaining": None, "unlimited": True, "expires": 0},
                {"name": "Unknown", "used": None, "remaining": None, "unlimited": False, "expires": None},
            ])

    def db(self, enabled=True, updated=None):
        sub = {"name": "test", "automation": {"enabled": False}}
        if updated is not None:
            sub["usage_updated"] = updated
        return {"subscriptions": {"subscription-id": sub},
                "nodes": [{"subscription": "subscription-id", "proxy": {"name": "node"},
                           "balance": enabled}], "balance_overrides": {}}

    def run_watch(self, db):
        lock = threading.Lock()
        with patch.object(automation.manager, "read", return_value=db), \
             patch.object(automation.subscriptions, "refresh_info") as refresh:
            automation.watch_info(StopOnce(), lock)
        return refresh.call_args_list, lock

    def test_enabled_node_polls_outside_configuration_queue(self):
        calls, lock = self.run_watch(self.db())
        self.assertEqual(len(calls), 1)
        self.assertEqual(calls[0].args, ("subscription-id",))
        self.assertEqual(calls[0].kwargs, {"automatic": True, "commit_lock": lock})

    def test_metadata_fetch_does_not_hold_either_mutation_lock(self):
        metadata = {"url": "https://example.test/feed", "profile": "standard"}
        db = {"subscriptions": {"id": metadata}}
        lock = threading.Lock()

        def fetch(_url, _profile, *, info_only):
            self.assertTrue(info_only)
            self.assertFalse(lock.locked())
            # Another thread must be able to acquire the configuration lock.
            result = []
            def try_lock():
                acquired = automation.clients.LOCK.acquire(blocking=False)
                result.append(acquired)
                if acquired:
                    automation.clients.LOCK.release()
            worker = threading.Thread(target=try_lock)
            worker.start()
            worker.join()
            self.assertEqual(result, [True])
            return [], {"total": 100}, {}

        with patch.object(automation.manager, "read", return_value=db), \
             patch.object(automation.manager, "put") as put, \
             patch.object(automation.subscriptions, "fetch", side_effect=fetch):
            automation.subscriptions.refresh_info("id", automatic=True, commit_lock=lock)
        put.assert_called_once()
        self.assertEqual(metadata["usage"], {"total": 100})

    def test_disabled_or_recent_subscription_is_skipped(self):
        self.assertEqual(self.run_watch(self.db(enabled=False))[0], [])
        recent = datetime.now(timezone.utc).strftime("%Y-%m-%d %H:%M UTC")
        self.assertEqual(self.run_watch(self.db(updated=recent))[0], [])

    def test_manual_override_controls_eligibility(self):
        db = self.db(enabled=True)
        db["balance_overrides"]["node"] = False
        self.assertFalse(automation.has_enabled_node(db, db["nodes"]))
        db["balance_overrides"]["node"] = True
        self.assertTrue(automation.has_enabled_node(db, db["nodes"]))

    def test_zero_interval_disables_metadata_requests(self):
        db = self.db()
        db["subscriptions"]["subscription-id"]["usage_interval"] = 0
        self.assertEqual(self.run_watch(db)[0], [])

    def test_editing_request_profile_invalidates_previous_provider_usage(self):
        sub = {"name": "test", "url": "https://example.test/feed", "profile": "standard",
               "usage": {"total": 100}, "usage_updated": "2026-11-28 11:50 UTC"}
        db = {"subscriptions": {"id": sub}}
        with patch.object(automation.manager, "read", return_value=db), \
                patch.object(automation.manager, "save"):
            automation.subscriptions.edit_subscription("id", "renamed", "", "standard")
            self.assertEqual(sub["usage"], {"total": 100})
            automation.subscriptions.edit_subscription("id", "renamed", "", "happ-hwid")
        self.assertNotIn("usage", sub)
        self.assertNotIn("usage_updated", sub)

    def test_custom_interval_controls_when_metadata_is_due(self):
        now = datetime(2026, 11, 28, 12, 0, tzinfo=timezone.utc)
        sub = {"usage_updated": "2026-11-28 11:50 UTC", "usage_interval": 30}
        with patch.object(automation.time, "time", return_value=now.timestamp()):
            self.assertFalse(automation.info_due(sub))
            sub["usage_interval"] = 10
            self.assertTrue(automation.info_due(sub))


if __name__ == "__main__":
    unittest.main()
