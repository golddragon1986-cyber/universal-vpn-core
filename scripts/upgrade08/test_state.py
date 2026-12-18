"""Synthetic fixtures only. No router, network, credentials or filesystem I/O."""
import hashlib
import json
import unittest

if __package__:
    from . import state
else:
    import state


def dump(obj):
    return json.dumps(obj).encode()


def active():
    return {"id": "0000000000000000", "channel": "DIRECT", "modules": {},
            "view": {"revision": 23, "draft": None}}


def files(config, traffic=None):
    volume = {"native/active.json": dump(config)}
    if traffic is not None:
        volume["native/traffic.json"] = dump(traffic)
    return volume


def counters(n):
    return {"since": 10, "sampled": 20, "source": "core", "save_error": False,
            **{axis: {key: {"upload": n, "download": n * 2}}
               for axis, key in zip(state.AXES,
                                    ("192.0.2.3", "profile-a", "SELECTOR", "RULE-SET"))}}


def trial():
    old, new = counters(40), counters(61)
    for i, record in enumerate((old, new), 1):
        keys = ("192.0.2.3", "profile-a", "SELECTOR", "RuleSet")
        record["_cursor"] = {
            "session": f"00000000-0000-4000-8000-00000000000{i}",
            "capped": False,
            "totals": {axis: {key: [42, 21]} for axis, key in zip(state.AXES, keys)},
        }
    return old, new


class Volume(unittest.TestCase):
    def test_initial_boot_and_rebuilt_view(self):
        old = active()
        new = {**old, "view": {"revision": 24, "version": "0.8b"}, "generation": 99,
               "edits": None, "overrides": None, "model": {}, "published_scenario_capture": True}
        before = state.snapshot(files(old))
        after = state.snapshot(files(new, counters(5)))
        status = {"active": old["id"], "channel": "DIRECT", "traffic": {}, "pending": False}
        state.verify(before, after, status=status)
        self.assertEqual(before["traffic"], {})
        self.assertEqual(before["settings"], after["settings"])

    def test_require_complete_committed_data(self):
        for volume in ({}, {"native/active.json": b'{"a":1,"a":2}'},
                       {"native/active.json": b'{"token":NaN}'},
                       {"native/active.json": b"not-json"}, files({}),
                       files({**active(), "staged": {}}),
                       files({**active(), "view": {"draft": {}}}),
                       files(active()) | {"native/router-pending.json": b"{}"}):
            with self.assertRaises(state.StateError):
                state.snapshot(volume)

    def test_settings_identity_and_no_plaintext_secrets(self):
        config = active()
        config["modules"] = {"network": {"clients": [{"address": "192.0.2.3"}]},
                             "vpn": {"hwid": "private-token", "subscriptions": {}},
                             "automation": {"tasks": {}}, "library": {}, "geo": {}}
        before = state.snapshot(files(config))
        self.assertNotIn("private-token", repr(before))
        reordered = {**config, "modules": dict(reversed(list(config["modules"].items())))}
        state.verify(before, state.snapshot(files(reordered)))
        for key in ("network", "vpn", "automation", "library", "geo"):
            changed = {"modules": {**config["modules"], key: {"changed": True}}}
            with self.assertRaises(state.StateError) as err:
                state.verify(before, state.snapshot(files({**config, **changed})))
            self.assertNotIn("private-token", str(err.exception))
        for key in ("id", "channel", "edits", "overrides"):
            with self.assertRaises(state.StateError):
                state.verify(before, state.snapshot(files({**config, key: "changed"})))

    def test_verify_files_and_status(self):
        base = files(active(), counters(40))
        after = state.snapshot(files(active(), counters(50)))
        for name in ("native/catalog.json", "clients/routeros.json", "native/.backup-key",
                     ".subscription-hwid", "native/core-log.json"):
            before = state.snapshot(base | {name: b"original"})
            with self.assertRaises(state.StateError):
                state.verify(before, after)
        before = state.snapshot(base)
        status = {"active": active()["id"], "channel": "DIRECT", "traffic": counters(44)}
        state.verify(before, after, status=status)
        for key, value in (("active", "other"), ("channel", "REJECT"),
                           ("pending", True), ("traffic", counters(39)), ("traffic", {})):
            with self.assertRaises(state.StateError):
                state.verify(before, after, status={**status, key: value})

    def test_quota_refresh_and_expired_cache(self):
        cfg = active()
        sub = {"url": "https://example.test/secret", "updated": 3, "usage_interval": 15}
        cfg["modules"]["vpn"] = {"subscriptions": {"sid": sub}}
        token = hashlib.sha256(f"sid\n{sub['url']}\nstandard".encode()).hexdigest()

        def sample(t, used):
            data = {token: {"updated": t, "used_bytes": used}}
            return state.snapshot(files(cfg) | {"native/usage.json": dump(data)})

        first = sample(10, 125)
        self.assertTrue(first["usage"])
        self.assertNotIn("secret", repr(first))
        state.verify(first, sample(11, 0))  # billing reset is possible
        state.verify(sample(1, 125), state.snapshot(files(cfg)))  # obsolete entry
        for other in (sample(10, 0), sample(9, 125), state.snapshot(files(cfg))):
            with self.assertRaises(state.StateError):
                state.verify(first, other)


class Accounting(unittest.TestCase):
    def test_all_buckets_nondecreasing(self):
        before = counters(100)
        after = counters(150)
        after.update({"sampled": 30, "live": {"192.0.2.3": 3}})
        after["rules"]["RuleSet"] = after["rules"].pop("RULE-SET")
        state.check_traffic(before, after)
        for axis in state.AXES:
            for field in ("upload", "download"):
                for bad in (1, -1, True, 2**64, "300", 55.0):
                    changed = counters(180)
                    next(iter(changed[axis].values()))[field] = bad
                    with self.assertRaises(state.StateError):
                        state.check_traffic(before, changed)
            with self.assertRaises(state.StateError):
                state.check_traffic(before, {**after, axis: {}})
        with self.assertRaises(state.StateError):
            state.check_traffic(before, {**after, "since": 45})
        with self.assertRaises(state.StateError):
            state.check_traffic(before, {**after, "save_error": True})

    def test_proven_growth_not_double_counted(self):
        old, new = trial()
        self.assertEqual(state.traffic_for_rollback(dump(old), dump(new)), dump(new))
        # A new row and an unmapped zero-flow row in the same session.
        new["nodes"]["node-b"] = {"upload": 3, "download": 2}
        new["_cursor"]["totals"]["nodes"].update({"node-b": [2, 3], "idle": [0, 0]})
        self.assertEqual(state.traffic_for_rollback(dump(old), dump(new)), dump(new))

    def test_rollback_prefers_original_on_ambiguous_growth(self):
        old, new = trial()
        original = dump(old)
        for raw in (None, b"broken", dump(old), dump(counters(61)),
                    dump({**new, "_cursor": old["_cursor"]}), dump({**new, "since": 11}),
                    dump({**new, "save_error": True}), dump({**new, "nodes": {}})):
            self.assertEqual(state.traffic_for_rollback(original, raw), original)
        new["_cursor"]["totals"]["clients"]["192.0.2.3"][1] = 4
        self.assertEqual(state.traffic_for_rollback(original, dump(new)), original)
        self.assertIsNone(state.traffic_for_rollback(None, b"bad"))

    def test_saturated_axis_uses_overflow_bucket(self):
        old, new = trial()
        for doc in (old, new):
            doc["nodes"].update({str(i): {"upload": 0, "download": 2} for i in range(1023)})
        new["_cursor"]["totals"]["nodes"]["new-profile"] = [5, 6]
        new["nodes"]["__other__"] = {"download": 5, "upload": 6}
        self.assertEqual(state.traffic_for_rollback(dump(old), dump(new)), dump(new))


if __name__ == "__main__":
    unittest.main()
