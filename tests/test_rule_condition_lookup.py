import io
import sys
import unittest
from pathlib import Path
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import routes_table_ui
import service_routes_panel as rules
from service_rule_conditions import parse


class RuleConditionLookupTests(unittest.TestCase):
    def test_ip_in_structured_rule_is_searchable_in_rules_and_routes(self):
        condition = parse("OR,((IP-CIDR,203.0.113.0/24),(DST-PORT,443))")
        structured = {"conditions": condition}
        flat = {"networks": ["203.0.113.0/24"]}

        self.assertEqual(rules.matching_services([structured, flat], " 203.0.113.42 "), [structured, flat])
        self.assertEqual(rules.matching_services([structured, flat], "198.51.100.42"), [])
        item = {**structured, "name": "Structured route", "target": "TRANSIT"}
        errors = []
        found = list(routes_table_ui.container_networks([(item, False)], set(), "203.0.113.128/25", errors, None))
        self.assertEqual([str(net) for net, *_ in found], ["203.0.113.0/24"])
        self.assertFalse(list(routes_table_ui.container_networks([(item, False)], set(), "2001:db8::1", errors, None)))
        self.assertEqual(errors, [])

    def test_domain_condition_search_listing_and_first_terminating_match(self):
        case = {
            "conditions": parse("AND,((DOMAIN-SUFFIX,example.test),(NOT,((DOMAIN,private.example.test))))"),
        }
        fallback = {"domains": ["example.test"]}
        disabled = {**fallback, "enabled": False}
        passthrough = {**fallback, "target": "PASS"}
        items = [disabled, passthrough, case, fallback]
        domains = ["www.example.test", "private.example.test"]

        self.assertEqual(rules.matching_services(items, "WWW.EXAMPLE.TEST."), items)
        self.assertEqual(list(rules.service_domains_for_listing(case)), ["example.test"])
        self.assertEqual(rules.effective_domain_rules(items, domains), dict(zip(domains, [case, fallback])))

    def test_transport_predicate_cannot_claim_domain_by_itself(self):
        scoped = {"conditions": parse("AND,((DOMAIN,example.test),(DST-PORT,443))")}
        unscoped = {"conditions": parse("OR,((DOMAIN,example.test),(DST-PORT,443))")}
        fallback = {"domains": ["example.test"]}

        self.assertEqual(rules.matching_services([scoped, unscoped], "example.test"), [scoped, unscoped])
        self.assertEqual(list(rules.service_domains_for_listing(scoped)), [])
        self.assertEqual(rules.effective_domain_rules([scoped, unscoped, fallback], ["example.test"]),
                         {"example.test": unscoped})
        self.assertEqual(rules.effective_domain_rules([scoped, fallback], ["example.test"]),
                         {"example.test": fallback})

    def test_mrs_suffix_only_keeps_distinct_search_and_ownership_semantics(self):
        item = {"geo_sets": ["GEO-" + "0" * 32 + "-domain"]}
        with patch.object(rules, "mrs_domains", side_effect=lambda _path: io.StringIO(".example.test\n")):
            self.assertEqual(rules.matching_services([item], "example.test"), [item])
            self.assertEqual(rules.effective_domain_rules([item], ["example.test", "www.example.test"]),
                             {"www.example.test": item})
