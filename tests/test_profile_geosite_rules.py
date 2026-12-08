import sys
import unittest
from pathlib import Path


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"))

from profile_geosite_rules import collect, convert


def provider(name, behavior="domain"):
    return {"type": "file", "behavior": behavior, "format": "text", "path": f"./{name}.txt"}


class ProfileGeoSiteRulesTest(unittest.TestCase):
    def test_planvpn_rules_preserve_route_order_and_convert_nested_geosite(self):
        rules = [
            "AND,((DST-PORT,443),(NETWORK,udp)),REJECT",
            "PROTOCOL,bittorrent,DIRECT",
            "OR,((GEOSITE,youtube),(AND,((GEOSITE,telegram),(NETWORK,tcp))),(GEOSITE,google-play),(GEOSITE,github)),PROFILE-POOL",
            "GEOIP,private,DIRECT,no-resolve",
            "GEOSITE,private,DIRECT",
            "OR,((DOMAIN-SUFFIX,ru),(GEOSITE,category-ru),(GEOSITE,epicgames)),DIRECT",
            "GEOIP,ru,DIRECT,no-resolve",
            "MATCH,PROFILE-POOL",
        ]
        wanted = {"youtube", "telegram", "google-play", "github", "private", "category-ru", "epicgames"}
        self.assertEqual(collect(rules), wanted)
        exported = {selector: {selector: provider(selector)} for selector in wanted}
        rewritten, dns, sniffer, files = convert(rules, providers_by_selector=exported)
        self.assertEqual(rewritten, [
            rules[0], rules[1],
            "OR,((RULE-SET,youtube),(AND,((RULE-SET,telegram),(NETWORK,tcp))),(RULE-SET,google-play),(RULE-SET,github)),PROFILE-POOL",
            rules[3], "RULE-SET,private,DIRECT",
            "OR,((DOMAIN-SUFFIX,ru),(RULE-SET,category-ru),(RULE-SET,epicgames)),DIRECT",
            rules[6], rules[7],
        ])
        self.assertIsNone(dns)
        self.assertIsNone(sniffer)
        self.assertEqual(set(files), wanted)

    def test_combines_provider_formats_and_guards_negation_against_hostless_connections(self):
        selector = "media@mobile@!paid"
        rules = [f"GEOSITE,{selector},PROXY", f"GEOSITE,!{selector},DIRECT,no-resolve",
                 f"NOT,((GEOSITE,!{selector})),REJECT"]
        mix = {"names": provider("names"), "patterns": provider("patterns", "classical")}
        self.assertEqual(collect(rules), {selector})
        rewritten, _, _, files = convert(rules, providers_by_selector={selector: mix})
        either = "OR,((RULE-SET,names),(RULE-SET,patterns))"
        positive = f"AND,((DOMAIN-REGEX,.+),({either}))"
        negative = f"AND,((DOMAIN-REGEX,.+),(NOT,(({either}))))"
        self.assertEqual(rewritten, [f"{positive},PROXY", f"{negative},DIRECT", f"NOT,(({negative})),REJECT"])
        self.assertEqual(files, mix)

    def test_dns_and_sniffer_preserve_order_and_unrepresentable_native_entries(self):
        dns = {
            "nameserver-policy": {"+.example.test": ["original"], "geosite:one,two@key": ["group"],
                                  "geosite:!private": ["negated"], "geosite:missing,two@key": ["missing"]},
            "proxy-server-nameserver-policy": {"GeoSite:one": ["node"]}, "listen": "127.0.0.1:53",
        }
        sniffer = {"force-domain": ["geosite:one,two@key", "geosite:one,!private"],
                   "skip-domain": ["+.native.example", "geosite:two@key"], "enable": True}
        self.assertEqual(collect([], dns, sniffer), {"one", "two@key", "missing"})
        exported = {"one": {"A": provider("A")},
                    "two@key": {"B1": provider("B1"), "B2": provider("B2", "classical")}}
        _, rewritten_dns, rewritten_sniffer, files = convert([], dns, sniffer, providers_by_selector=exported)
        self.assertEqual(list(rewritten_dns["nameserver-policy"].items()), [
            ("+.example.test", ["original"]), ("rule-set:A,B1,B2", ["group"]),
            ("geosite:!private", ["negated"]), ("geosite:missing,two@key", ["missing"]),
        ])
        self.assertEqual(rewritten_dns["proxy-server-nameserver-policy"], {"rule-set:A": ["node"]})
        self.assertEqual(rewritten_dns["listen"], dns["listen"])
        self.assertEqual(rewritten_sniffer, {"force-domain": ["rule-set:A,B1,B2", "geosite:one,!private"],
                                             "skip-domain": ["+.native.example", "rule-set:B1,B2"], "enable": True})
        self.assertIn("geosite:one,two@key", dns["nameserver-policy"])
        self.assertEqual(sniffer["skip-domain"][-1], "geosite:two@key")
        self.assertEqual(set(files), {"A", "B1", "B2"})

    def test_unrelated_regex_and_unavailable_source_rule_stay_intact(self):
        rules = ["DOMAIN-REGEX,^(prefix,GEOSITE,example),DIRECT", " OR, ((GEOSITE,unavailable), (DOMAIN,local)), DIRECT"]
        self.assertEqual(collect(rules), {"unavailable"})
        self.assertEqual(convert(rules, providers_by_selector={}), (rules, None, None, {}))

    def test_logical_target_is_separate_from_nested_geoip_parameters(self):
        rule = "AND,((GEOSITE,private),(GEOIP,private,no-resolve)),DIRECT"
        invalid = rule + ",no-resolve"
        exported = {"private": {"private-set": provider("private-set")}}
        rewritten, _, _, _ = convert([rule, invalid], providers_by_selector=exported)
        self.assertEqual(rewritten, ["AND,((RULE-SET,private-set),(GEOIP,private,no-resolve)),DIRECT", invalid])
