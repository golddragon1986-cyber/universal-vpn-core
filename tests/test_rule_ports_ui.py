import sys
import unittest
from pathlib import Path
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"))
import service_routes_panel as rules
from ui_i18n import LANGUAGE


class RulePortsUiTests(unittest.TestCase):
    def render_rule(self, ports=None):
        rule = {"id": "test-rule", "name": "Test rule", "target": "SELECTOR",
                "dns_answer": "real-ip", "domains": ["example.test"]}
        if ports:
            rule["port_matches"] = ports
        token = LANGUAGE.set("en")
        try:
            with patch.object(rules, "read_services", return_value=[rule]), \
                    patch("routing_panel.read_settings", return_value={"main_proxy": "DIRECT", "quick_scenario": "all"}), \
                    patch("geodata_panel.entries", return_value={}), \
                    patch("vpn_balancers.route_labels", return_value={}), \
                    patch("transit_mode.capture_mode", return_value=None):
                return rules.render_services({"edit": ["0"]}, ["SELECTOR", "DIRECT"], editor_only=True)
        finally:
            LANGUAGE.reset(token)

    def test_ports_disable_dns_and_render_english_help(self):
        page = self.render_rule([{"protocol": "udp", "ports": "53,5353"}])
        self.assertIn('id="service-dns-answer" name="dns_answer" aria-describedby="rule-dns-port-hint" disabled', page)
        self.assertIn('id="rule-dns-answer-hint" hidden', page)
        self.assertIn('id="rule-dns-port-hint">Rules with ports use the scenario’s DNS settings.</p>', page)
        self.assertRegex(page, r'<option value="real-ip" selected>Real IP</option>')
        self.assertIn("Protocols and destination ports", page)
        self.assertIn("Destination ports", page)
        self.assertIn("Add protocol and ports", page)
        self.assertIn("DNS answer for domains", page)
        self.assertNotRegex(page, r"Порты назначения|DNS-ответ для доменов|используется DNS сценария")
        self.assertIn('name="destination_ports" value="53,5353"', page)

    def test_normal_rule_keeps_dns_select_editable(self):
        page = self.render_rule()
        self.assertIn('id="service-dns-answer" name="dns_answer" aria-describedby="rule-dns-answer-hint">', page)
        self.assertIn('id="rule-dns-port-hint" hidden', page)
        self.assertIn('id="rule-dns-answer-hint">Transit always uses FakeIP for domains.</p>', page)
        self.assertEqual(page.count('name="destination_ports"'), 1)  # Only the inert template row.
