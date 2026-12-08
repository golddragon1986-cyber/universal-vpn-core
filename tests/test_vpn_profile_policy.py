import json
import sys
import unittest
from pathlib import Path


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

from vpn_profile_policy import parse_policy, rank_outbounds


def profile(**settings):
    return {
        "outbounds": [{"tag": tag} for tag in (
            "proxy-a", "proxy-b", "proxy-c", "proxy-d", "not-a-proxy", "direct",
        )],
        "routing": {"balancers": [{
            "tag": "auto",
            "selector": ["proxy-"],
            "strategy": {"type": "leastLoad", "settings": {"expected": 2, **settings}},
            "fallbackTag": "direct",
        }]},
        "burstObservatory": {
            "subjectSelector": ["proxy-"],
            "pingConfig": {
                "destination": "https://probe.example/generate_204",
                "connectivity": "https://network.example/generate_204",
                "interval": "1m",
                "timeout": "2s500ms",
                "sampling": 3,
                "httpMethod": " HEAD ",
            },
        },
    }


class VpnProfilePolicyTests(unittest.TestCase):
    def test_policy_serializes_actual_candidate_prefixes_and_probe_settings(self):
        source = profile(expected=2)
        source["burstObservatory"]["subjectSelector"] = ["proxy-a", "proxy-b", "direct"]
        policy = json.loads(json.dumps(parse_policy(source)))
        self.assertEqual(policy["candidate_tags"], ["proxy-a", "proxy-b", "proxy-c", "proxy-d"])
        self.assertEqual(policy["observe_tags"], ["proxy-a", "proxy-b", "direct"])
        self.assertEqual(policy["fallback_tag"], "direct")
        self.assertEqual(policy["expected"], 2)
        self.assertEqual(policy["probe"], {
            "mode": "burst",
            "url": "https://probe.example/generate_204",
            "connectivity": "https://network.example/generate_204",
            "interval_seconds": 60,
            "timeout_seconds": 2.5,
            "sampling": 3,
            "http_method": "HEAD",
        })

    def test_prefers_low_jitter_then_average_and_skips_unobserved_tags(self):
        source = profile()
        source["burstObservatory"]["subjectSelector"] = ["proxy-a", "proxy-b", "proxy-c"]
        observations = {
            "proxy-a": [(7, 10), (8, 30)],
            "proxy-b": [(7, 80), (8, 84)],
            "proxy-c": [(7, 60), (8, 64)],
            "proxy-d": [(7, 5), (8, 5)],
            "not-a-proxy": [(7, 1), (8, 1)],
        }
        self.assertEqual(rank_outbounds(parse_policy(source), observations, now=10), ("proxy-c", "proxy-b"))

    def test_one_success_has_half_mean_deviation_and_literal_cost_applies(self):
        observations = {
            "proxy-a": [(8, 20)],
            "proxy-b": [(7, 10), (8, 40)],
        }
        self.assertEqual(rank_outbounds(parse_policy(profile()), observations, now=10), ("proxy-a", "proxy-b"))
        cost = [{"match": "proxy-a", "value": 4}]
        policy = parse_policy(profile(costs=cost))
        self.assertEqual(rank_outbounds(policy, observations, now=10), ("proxy-b", "proxy-a"))

    def test_sample_capacity_age_loss_and_max_rtt_are_applied_before_selection(self):
        observations = {
            "proxy-a": [(350, 1), (380, 50), (390, None), (400, None)],
            "proxy-b": [(380, 90), (390, 100), (400, 110)],
            "proxy-c": [(30, 50), (400, None)],
            "proxy-d": [(60, 75), (400, None)],
        }
        policy = parse_policy(profile(maxRTT="100ms", tolerance=0.5))
        self.assertEqual(rank_outbounds(policy, observations, now=400), ("proxy-d",))
        self.assertEqual(rank_outbounds(policy, observations, now=1000), ("direct",))
        self.assertEqual(rank_outbounds(policy, {}, now=400), ("direct",))

    def test_baselines_can_enlarge_pool_or_select_fallback(self):
        observations = {
            "proxy-a": [(1, 50), (2, 50)],
            "proxy-b": [(1, 49), (2, 51)],
            "proxy-c": [(1, 42), (2, 58)],
        }
        self.assertEqual(
            rank_outbounds(parse_policy(profile(baselines=["10ms"])), observations, now=10),
            ("proxy-a", "proxy-b", "proxy-c"),
        )
        self.assertEqual(
            rank_outbounds(parse_policy(profile(expected=0, baselines=["5ms"])),
                           {"proxy-c": observations["proxy-c"]}, now=10),
            ("direct",),
        )

    def test_simple_observatory_uses_most_recent_probe_and_current_status(self):
        source = profile(tolerance=0.1)
        del source["burstObservatory"]
        source["observatory"] = {"subjectSelector": ["proxy-"], "probeInterval": "30s"}
        policy = parse_policy(source)
        self.assertEqual(policy["probe"]["http_method"], "GET")
        observations = {
            "proxy-a": [(5, 5), (8, None)],
            "proxy-b": [(7, None), (8, 6)],
        }
        self.assertEqual(rank_outbounds(policy, observations, now=10), ("proxy-b",))

    def test_rejects_ambiguous_balancer_and_unknown_fallback(self):
        source = profile()
        source["routing"]["balancers"].append({**source["routing"]["balancers"][0], "tag": "another"})
        with self.assertRaisesRegex(ValueError, "one leastLoad"):
            parse_policy(source)
        self.assertEqual(parse_policy(source, balancer_tag="another")["balancer_tag"], "another")
        source["routing"]["balancers"][0]["fallbackTag"] = "missing"
        with self.assertRaisesRegex(ValueError, "fallback outbound"):
            parse_policy(source, balancer_tag="auto")
