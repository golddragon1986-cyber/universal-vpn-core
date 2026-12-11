import re
import sys
import unittest
from pathlib import Path
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))
import proxy_manager


def render_feed(standalone=True):
    servers = ["SV", "FL", "FR"]
    groups = ["Blocked", "Except", "All"]
    profiles = [{"name": route, "route": route, "members": servers} for route in groups]
    if standalone:
        profiles.extend({"name": name, "members": [name], "standalone": True} for name in servers)
    sub = {"name": "test", "provider_profiles": profiles}
    managed = {name: {"proxy": {"name": name, "type": "vless"}, "subscription": "sub"}
               for name in reversed(servers)}
    for route in reversed(groups):
        managed[route] = {"proxy": {"name": route, "type": "socks5"}, "subscription": "sub",
                          "provider_profile_key": route}
    db = {"subscriptions": {"sub": sub}, "nodes": list(managed.values())}
    snapshot = proxy_manager.RenderSnapshot(db, managed, list(managed), {}, {}, 0)
    with patch("vpn_editor.render", return_value=""), patch("vpn_editor.assets", return_value=""):
        return proxy_manager.render(subscription_controls="", subscription_groups={"sub": ("test", "", "", "", "")},
                                    snapshot=snapshot)


class SubscriptionDisplayTests(unittest.TestCase):
    def test_explicit_servers_are_counted_once_in_provider_order_even_when_pooled(self):
        html = render_feed()
        self.assertIn("<small>(6)</small>", html)
        self.assertEqual(re.findall(r'name="selected" value="([^"]+)"', html),
                         ["Blocked", "Except", "All", "SV", "FL", "FR"])
        self.assertEqual(html.count(' data-vpn-profile-member data-vpn-standalone>'), 3)
        self.assertEqual(html.count(' data-vpn-profile-members='), 3)

    def test_implicit_members_are_only_counted_as_part_of_a_pool(self):
        html = render_feed(standalone=False)
        self.assertIn("<small>(3)</small>", html)
        self.assertEqual(html.count(' data-vpn-profile-member>'), 3)
        self.assertNotIn(' data-vpn-standalone>', html)
