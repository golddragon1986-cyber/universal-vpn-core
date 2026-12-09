import sys
import unittest
from pathlib import Path
from unittest.mock import patch


PACKAGE = Path(__file__).resolve().parents[1] / "vendor" / "panel"
sys.path.insert(0, str(PACKAGE / "panel"))
import dns_panel


class DNSGroupConfigurationTests(unittest.TestCase):
    def setUp(self):
        self.template = (PACKAGE / "default-config.yaml").read_text(encoding="utf-8")

    def test_selected_scenario_needs_its_own_fake_ip_option(self):
        routing = {"quick_scenario": "whitelist"}
        common = {"version": 2, "fake_ip": True, "groups": []}

        updated = dns_panel._with_group_fake_ip(self.template, routing, None, common, profile_upstream=None)
        self.assertIn("  enhanced-mode: redir-host\n", updated)
        self.assertNotIn("# BEGIN DNS GROUP FAKE-IP", updated)

    def test_scoped_group_enables_fake_ip_only_for_its_domains(self):
        routing = {"quick_scenario": "blocked"}
        values = {"version": 3, "groups": [
            {"enabled": True, "fake_ip": True, "zones": ["full:video.example", "+.media.example"]},
            {"enabled": True, "fake_ip": False, "zones": []},
        ]}
        template = self.template.replace("  fake-ip-filter:\n", "  fake-ip-filter:\n"
                                         "    # SERVICE REJECT DNS fake-ip-filter BEGIN\n"
                                         "    - DOMAIN,blocked.example,real-ip\n"
                                         "    # SERVICE REJECT DNS fake-ip-filter END\n", 1)

        updated = dns_panel._with_group_fake_ip(template, routing, None, values, profile_upstream=None)
        block = updated.split("# BEGIN DNS GROUP FAKE-IP\n", 1)[1].split("# END DNS GROUP FAKE-IP", 1)[0]
        self.assertIn("  enhanced-mode: fake-ip\n", updated)
        self.assertIn("DOMAIN,video.example,fake-ip", block)
        self.assertIn("DOMAIN-SUFFIX,media.example,fake-ip", block)
        self.assertIn("MATCH,real-ip", block)
        self.assertLess(updated.index("DOMAIN,blocked.example,real-ip"), updated.index("DOMAIN,video.example,fake-ip"))
        self.assertEqual(dns_panel._with_group_fake_ip(updated, routing, None, values, profile_upstream=None), updated)

    def test_legacy_profile_does_not_inherit_the_common_fake_ip_switch(self):
        common = {"version": 3, "fake_ip": True, "groups": [
            {"enabled": True, "fake_ip": True, "zones": []},
        ]}
        with patch("vpn_profile_runtime.profile_model", return_value={"dns": {"enable": True}}):
            updated = dns_panel._with_group_fake_ip(self.template, {}, {"proxy": {"name": "sweden"}},
                                                    common, profile_upstream="tcp://127.0.0.1:11425")
        self.assertIn("  enhanced-mode: redir-host\n", updated)

    def test_exact_and_suffix_zones_use_the_common_group_dispatcher(self):
        rows = [{"enabled": True, "zones": ["full:video.example", "+.media.example", "geosite:private"]}]
        block = dns_panel.dns_section(self.template)[0]
        updated = dns_panel.with_server_zones(block, rows)

        self.assertIn('"video.example": "tcp://127.0.0.1:1054"', updated)
        self.assertIn('"+.media.example": "tcp://127.0.0.1:1054"', updated)
        self.assertNotIn("+.full:", updated)
        self.assertNotIn("+.geosite:", updated)
