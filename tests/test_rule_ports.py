import copy
import sys
import unittest
from pathlib import Path
from unittest.mock import patch
from urllib.parse import parse_qs, urlencode

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"))
import service_routes_panel as rules


class RulePortsTests(unittest.TestCase):
    def setUp(self):
        self.saved = []

        def save(items, original, message):
            self.saved[:] = copy.deepcopy(items)
            return "Saved"

        self.enterContext(patch.object(rules, "read_services", side_effect=lambda: copy.deepcopy(self.saved)))
        self.enterContext(patch.object(rules, "apply_services", side_effect=save))
        self.enterContext(patch.object(rules, "route_targets", return_value=["SELECTOR"]))
        self.enterContext(patch("routing_panel.read_settings", return_value={"main_proxy": "LOADBALANCE"}))

    def save_rule(self, index=-1, **fields):
        form = {"action": "service_save", "index": str(index), "name": "Sample", **fields}
        return rules.handle_action(parse_qs(urlencode(form, doseq=True)))

    def test_saves_port_only_rule_and_preserves_or_clears_rows_on_edit(self):
        self.save_rule(port_matches_present="1", port_protocol=["tcp", "udp"],
                       destination_ports=["80, 443; 8000 – 8010 0080", "443"])
        entry, = self.saved
        expected = [{"protocol": "tcp", "ports": "80,443,8000-8010"},
                    {"protocol": "udp", "ports": "443"}]
        self.assertEqual(entry["port_matches"], expected)
        self.assertEqual(rules.service_rule_count(entry), 2)
        self.assertFalse(entry["routeros_export"])
        self.save_rule(0, domains="example.test")
        self.assertEqual(self.saved[0]["port_matches"], expected)
        self.assertEqual(rules.effective_domain_rules(self.saved, ["example.test"]), {})
        self.save_rule(0, domains="example.test", port_matches_present="1")
        self.assertNotIn("port_matches", self.saved[0])

    def test_rejects_bad_ports_and_unpaired_fields_before_saving(self):
        for protocol, ports in (("udp", "0"), ("tcp", "65536"), ("tcp", "500-300"),
                                ("icmp", "443"), ("udp", ""), ("tcp", "443),DIRECT")):
            with self.subTest(protocol=protocol, ports=ports), self.assertRaises(ValueError):
                self.save_rule(port_matches_present="1", port_protocol=[protocol], destination_ports=[ports])
        self.assertEqual(self.saved, [])
