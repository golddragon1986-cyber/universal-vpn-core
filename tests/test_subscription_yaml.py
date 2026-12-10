import base64
from pathlib import Path
import sys
import unittest


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

import vpn_subscriptions as subscriptions


PLACEHOLDER = """\
  - name: Instructions
    type: ss
    server: 0.0.0.0
    port: 1
    cipher: aes-128-gcm
    password: placeholder
"""

FEED = """\
mixed-port: 7890
external-controller: 0.0.0.0:9090
secret: fake-controller-password
dns:
  nameserver:
    - 192.0.2.53
proxies:
  - name: "Riga #1"
    type: vless
    server: riga.example.test
    port: 443
    uuid: 12345678-1234-1234-1234-123456789abc
    flow: xtls-rprx-vision
    tls: true
    udp: true
    servername: tls.example.test
    client-fingerprint: chrome
    reality-opts:
      public-key: "example_public-key"
      short-id: "000012"
  - name: "Warsaw: relay"
    type: ss
    server: warsaw.example.test
    port: 8443
    cipher: aes-128-gcm
    password: "example:# A quoted password"
""" + PLACEHOLDER + """\
proxy-groups:
  - name: From the provider
    type: select
    proxies: ["Riga #1"]
rules:
  - MATCH,From the provider
"""


class SubscriptionYamlTests(unittest.TestCase):
    def test_imports_only_native_proxies_from_plain_or_base64_yaml(self):
        encoded = base64.urlsafe_b64encode(FEED.encode("utf-8")).decode("ascii").rstrip("=")
        wrapped = "\n".join(encoded[index:index + 64] for index in range(0, len(encoded), 64))
        for transport, text in (("yaml", FEED), ("base64 yaml", wrapped)):
            with self.subTest(transport=transport):
                groups = []
                nodes = subscriptions.parse_response(text, "mihomo", profile_groups=groups)

                self.assertEqual(groups, [])
                self.assertEqual([node["name"] for node in nodes], ["Riga #1", "Warsaw: relay"])
                self.assertEqual(nodes[0]["server"], "riga.example.test")
                self.assertEqual(nodes[0]["flow"], "xtls-rprx-vision")
                self.assertEqual(nodes[0]["reality-opts"],
                                 {"public-key": "example_public-key", "short-id": "000012"})
                self.assertIs(nodes[0]["tls"], True)
                self.assertEqual(nodes[1]["password"], "example:# A quoted password")
                self.assertFalse(any({"mixed-port", "external-controller", "secret", "dns", "proxy-groups", "rules"}
                                     & node.keys() for node in nodes))

    def test_requires_a_real_node_in_a_native_feed(self):
        with self.assertRaises(ValueError):
            subscriptions.parse_response("proxies:\n" + PLACEHOLDER, "mihomo", profile_groups=[])

    def test_skips_unsupported_proxy_in_a_structurally_valid_feed(self):
        invalid = FEED.replace('    type: ss\n    server: warsaw.example.test',
                               '    type: unrecognized\n    server: warsaw.example.test', 1)
        skipped = []
        result = subscriptions.parse_response(invalid, "mihomo", skipped=skipped)
        self.assertEqual([node["name"] for node in result], ["Riga #1"])
        self.assertEqual(skipped, [2])

    def test_rejects_duplicate_connection_keys_and_yaml_aliases(self):
        duplicate = FEED.replace("server: riga.example.test",
                                 "server: original.example.test\n    server: riga.example.test", 1)
        alias = FEED.replace('- name: "Riga #1"', '- &relay\n    name: "Riga #1"', 1)
        alias = alias.replace("proxy-groups:\n", "  - *relay\nproxy-groups:\n", 1)
        for kind, text in (("duplicate", duplicate), ("alias", alias)):
            with self.subTest(kind=kind), self.assertRaises(ValueError):
                subscriptions.parse_response(text, "mihomo", profile_groups=[])

    def test_malformed_yaml_error_does_not_expose_supplied_password(self):
        secret = "synthetic-password-that-must-not-leak"
        malformed = FEED.replace('"example:# A quoted password"', f"[{secret}", 1)
        with self.assertRaises(ValueError) as error:
            subscriptions.parse_response(malformed, "mihomo", profile_groups=[])
        self.assertNotIn(secret, str(error.exception))

    def test_rejects_file_options_inside_remote_proxy_configuration(self):
        plugin = FEED.replace('    cipher: aes-128-gcm', '    plugin-opts: {certificate: local.pem}\n    cipher: aes-128-gcm', 1)
        with self.assertRaises(ValueError):
            subscriptions.parse_response(plugin, "mihomo", profile_groups=[])
