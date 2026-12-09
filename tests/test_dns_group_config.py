import sys
import unittest
from itertools import product
from pathlib import Path
from unittest.mock import patch


PACKAGE = Path(__file__).resolve().parents[1] / "vendor" / "panel"
sys.path.insert(0, str(PACKAGE / "panel"))
import dns_panel
import quick_scenarios
from service_network_policy import dns_answer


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
        self.assertIn("    - MATCH,real-ip", updated)
        self.assertLess(updated.index("DOMAIN,blocked.example,real-ip"), updated.index("DOMAIN,video.example,fake-ip"))
        self.assertEqual(dns_panel._with_group_fake_ip(updated, routing, None, values, profile_upstream=None), updated)

    def test_domain_routing_presets_inherit_fake_ip_without_overriding_domain_rules(self):
        legacy = {"version": 2, "fake_ip": True, "groups": []}
        grouped = {"version": 3, "fake_ip": True, "groups": [
            {"enabled": True, "fake_ip": True, "zones": ["full:scoped.example"]},
            {"enabled": True, "fake_ip": True, "zones": []},
        ]}
        for kind, cloned, common in product(("blocked", "outside-ru"), (False, True), (legacy, grouped)):
            with self.subTest(kind=kind, cloned=cloned, dns_version=common["version"]):
                scenario = "scenario-1" if cloned else kind
                routing = {"main_proxy": "LOADBALANCE", "quick_scenario": scenario, "outside_ru_geodata": True}
                if cloned:
                    routing["scenario_profiles"] = {scenario: {"base": kind}}
                with patch("routing_panel.read_settings", return_value=routing), \
                        patch("provider_priority.active_profile", return_value=None), \
                        patch.object(dns_panel, "read_settings", return_value=common):
                    self.assertFalse(dns_panel.tunnel_mode())
                    real_ip = dns_panel.real_ip_default()
                    self.assertFalse(real_ip)
                    direct = dns_answer({}, "DIRECT", real_ip_default=real_ip)
                    vpn = dns_answer({}, "LOADBALANCE", real_ip_default=real_ip)
                    template = self.template.replace(
                        "    # END SERVICE-FAKE-IP",
                        f"    - DOMAIN,lan.example,{direct}\n"
                        f"    - RULE-SET,VPN-GEODAT,{vpn}\n"
                        "    # END SERVICE-FAKE-IP",
                    )
                    updated = dns_panel._with_group_fake_ip(template, routing, None, common, profile_upstream=None)
                    with patch("service_rule_conditions.applied_conditions", return_value=[]), \
                            patch("provider_priority.compose", side_effect=lambda text, *_args, **_kwargs: text):
                        result = quick_scenarios.compose(updated, routing)
                    dns = dns_panel.dns_section(result)[0]

                self.assertIn("  enhanced-mode: fake-ip\n", dns)
                if common["groups"]:
                    self.assertIn("DOMAIN,scoped.example,fake-ip", dns)
                self.assertNotIn("MATCH,fake-ip", dns)
                fallback = dns.index("MATCH,real-ip")
                self.assertLess(dns.index("DOMAIN,lan.example,real-ip"), fallback)
                self.assertLess(dns.index("RULE-SET,VPN-GEODAT,fake-ip"), fallback)

    def test_domain_routing_presets_respect_scenario_fake_ip_disabled(self):
        common = {"version": 2, "fake_ip": True, "groups": []}
        override = {"version": 2, "fake_ip": False, "groups": []}
        for kind in ("blocked", "outside-ru"):
            with self.subTest(kind=kind):
                routing = {"main_proxy": "LOADBALANCE", "quick_scenario": kind,
                           "scenario_profiles": {kind: {"dns": override}}}
                with patch("routing_panel.read_settings", return_value=routing), \
                        patch("provider_priority.active_profile", return_value=None), \
                        patch.object(dns_panel, "read_settings",
                                     side_effect=lambda *, shared=False: common if shared else override):
                    self.assertTrue(dns_panel.tunnel_mode())
                    self.assertTrue(dns_panel.real_ip_default())
                    updated = dns_panel._with_group_fake_ip(self.template, routing, None, override,
                                                            profile_upstream=None)
                self.assertIn("  enhanced-mode: redir-host\n", updated)
                self.assertNotIn("MATCH,fake-ip", updated)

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
