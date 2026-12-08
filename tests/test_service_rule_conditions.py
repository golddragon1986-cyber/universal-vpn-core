import sys
import unittest
from pathlib import Path


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"))
from service_rule_conditions import MAX_DEPTH, expression, leaves, parse


class ServiceRuleConditionsTests(unittest.TestCase):
    def test_round_trip_nested_operators_and_no_resolve(self):
        source = ("AND,((NETWORK,udp),(OR,((DST-PORT,443),(NOT,((GEOIP,private,no-resolve))))))")
        tree = parse(source)
        self.assertEqual(list(leaves(tree)), [
            {"kind": "NETWORK", "value": "udp", "no_resolve": False},
            {"kind": "DST-PORT", "value": "443", "no_resolve": False},
            {"kind": "GEOIP", "value": "private", "no_resolve": True},
        ])
        self.assertEqual(tree["children"][1]["children"][1]["kind"], "NOT")
        self.assertEqual(expression(tree), source)

    def test_round_trip_keeps_leaf_regex_and_spacing(self):
        standalone = r"DOMAIN-REGEX,^[\(]|(two words)$"
        nested = r"OR,((DOMAIN-REGEX,^([a-z]+|two words)\.example$ ),(DOMAIN-SUFFIX, example.net ))"
        for source in (standalone, nested):
            with self.subTest(source=source):
                self.assertEqual(expression(parse(source)), source)
        self.assertEqual(expression(parse("OR,((DOMAIN,a), (DOMAIN,b))")), "OR,((DOMAIN,a),(DOMAIN,b))")

    def test_accepted_source_target_and_ipv6_conditions(self):
        cases = {
            "SRC-PORT,1024-2048": "1024-2048",
            "SRC-GEOIP,ru": "ru",
            "SRC-IP-CIDR,192.0.2.0/24": "192.0.2.0/24",
            "IP-CIDR6,2001:db8::/32,no-resolve": "2001:db8::/32",
            "GEOSITE,category-ru": "category-ru",
            "PROTOCOL,bittorrent": "bittorrent",
        }
        for source, value in cases.items():
            with self.subTest(source=source):
                self.assertEqual(parse(source)["value"], value)
                self.assertEqual(expression(parse(source)), source)

    def test_rejects_routing_targets_malformed_groups_and_untyped_tree(self):
        for source in ("DOMAIN,example.net,DIRECT", "MATCH", "RULE-SET,pool", "NOT,((DOMAIN,a),(DOMAIN,b))",
                       "AND,((DOMAIN,a))", "OR,((DOMAIN,a),(DOMAIN,b)", "NOT,((PROTOCOL,bittorrent))",
                       "GEOIP,private\n", "DOMAIN-REGEX,a{1,2}", "DOMAIN,,no-resolve"):
            with self.subTest(source=source), self.assertRaises(ValueError):
                parse(source)
        leaf = parse("DOMAIN,example.net")
        with self.assertRaises(ValueError):
            expression({**leaf, "target": "DIRECT"})
        with self.assertRaises(ValueError):
            expression({**leaf, "no_resolve": "false"})
        with self.assertRaises(ValueError):
            expression({"kind": "NOT", "children": [parse(r"DOMAIN-REGEX,\(")]})

    def test_enforces_backend_nesting_limit(self):
        tree = parse("DOMAIN,example.net")
        for _ in range(MAX_DEPTH):
            tree = {"kind": "NOT", "children": [tree]}
        source = expression(tree)
        self.assertEqual(parse(source), tree)
        with self.assertRaises(ValueError):
            expression({"kind": "NOT", "children": [tree]})
        with self.assertRaises(ValueError):
            parse(f"NOT,(({source}))")
