import base64
import json
from pathlib import Path
import sys
import unittest
from urllib.parse import quote


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

from vpn_happ_subscription import parse_envelope


CONNECTION = "vless://12345678-1234-1234-1234-123456789abc@vpn.example.test:443#VPN"


def encoded(text):
    return base64.urlsafe_b64encode(text.encode()).decode()


class HappSubscriptionTests(unittest.TestCase):
    def test_extracts_plain_and_base64_envelopes_with_header_precedence(self):
        body = "\n".join((
            "#profile-title: Body title",
            "#announce: base64:" + encoded("Обновление подписки"),
            "#profile-update-interval: 3",
            "#providerid provider_123",
            "#routing-enable: 0",
            "#support-url: https://support.example.test/contact",
            "#subscription-userinfo: upload=1; download=2; total=50; expire=0",
            "#change-user-agent: ignored",
            "#socks-auth-password: ignored",
            CONNECTION,
        ))
        headers = {"Profile-Title": "Header title", "Profile-Web-Page-Url": "https://portal.example.test",
                   "Profile-Update-Interval": "invalid", "Cookie": "ignored"}
        expected = {
            "profile-title": "Header title", "announce": "Обновление подписки", "profile-update-interval": 3,
            "providerid": "provider_123", "routing-enable": False, "support-url": "https://support.example.test/contact",
            "subscription-userinfo": "upload=1; download=2; total=50; expire=0",
            "profile-web-page-url": "https://portal.example.test",
        }
        for variant in (body, encoded(body)):
            self.assertEqual(parse_envelope(variant, headers), (CONNECTION, expected))

    def test_retains_complete_routing_object_for_the_compiler(self):
        profile = {"Name": "Test", "GlobalProxy": True, "DirectSites": ["geosite:ru"],
                   "RouteOrder": "direct-block-proxy", "UseChunkFiles": True,
                   "ProxyIp": ["geoip:telegram"], "DnsHosts": {"dns.example.test": ["192.0.2.53"]},
                   "Geositeurl": "https://geo.example.test/geosite.dat", "FutureRouteField": "inert"}
        payload = encoded(json.dumps(profile))
        for action in ("add", "onadd"):
            link = "happ://routing/" + action + "/" + quote(payload, safe="")
            body = link + "\n" + CONNECTION
            with self.subTest(action=action):
                self.assertEqual(parse_envelope(body),
                                 (CONNECTION, {"routing": {"action": action, "profile": profile}}))
        self.assertEqual(parse_envelope(body, {"Routing": "happ://routing/off"}),
                         (CONNECTION, {"routing": {"action": "off"}}))

    def test_malformed_routing_and_unsafe_links_do_not_interfere_with_import(self):
        body = "\n".join(("happ://routing/onadd/invalid^base64",
                          "happ://routing/add/" + encoded('{"Name":"First","Name":"Second"}'),
                          "happ://routing/add/" + encoded('{"LastUpdated":1e309}'),
                          "#support-url: javascript:alert(1)",
                          "#profile-web-page-url: https://user:password@portal.example.test",
                          CONNECTION))
        self.assertEqual(parse_envelope(body), (CONNECTION, {}))

    def test_json_is_preserved_and_display_metadata_is_bounded(self):
        source = '[{"remarks": "Test", "outbounds": []}]'
        title = "Рига " * 7
        headers = {"profile-title": encoded(title), "announce": "a" * 250}
        self.assertEqual(parse_envelope(encoded(source), headers),
                         (source, {"profile-title": title[:25], "announce": "a" * 200}))
