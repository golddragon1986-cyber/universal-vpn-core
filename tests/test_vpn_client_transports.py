import copy
import sys
import unittest
from pathlib import Path


PANEL = Path(__file__).resolve().parents[1] / 'vendor' / 'panel' / 'panel'
sys.path.insert(0, str(PANEL))
from vpn_clients import convert


TROJAN = {
    'name': 'Node', 'type': 'trojan', 'server': 'vpn.example', 'port': 443,
    'password': 'test-auth', 'sni': 'tls.example', 'alpn': ['http/1.1'],
}
VLESS = {
    'name': 'Node', 'type': 'vless', 'server': 'vpn.example', 'port': 443,
    'uuid': 'de305d54-75b4-431b-adb2-eb6b9e546014', 'tls': True,
}


class ClientTransportTests(unittest.TestCase):
    def test_trojan_alpn_and_sni_reach_each_native_tls_configuration(self):
        xray = convert(TROJAN, 'xray')['streamSettings']['tlsSettings']
        sing_box = convert(TROJAN, 'sing-box')['tls']
        self.assertEqual((xray['serverName'], xray['alpn']), ('tls.example', ['http/1.1']))
        self.assertEqual((sing_box['server_name'], sing_box['alpn']), ('tls.example', ['http/1.1']))

    def test_incompatible_alpn_fails_before_building_a_config(self):
        with self.assertRaisesRegex(ValueError, 'ALPN'):
            convert({**VLESS, 'tls': False, 'alpn': ['h2']}, 'sing-box')
        with self.assertRaisesRegex(ValueError, 'ALPN'):
            convert({**VLESS, 'reality-opts': {'public-key': 'key'}, 'alpn': ['h2']}, 'xray')

    def test_httpupgrade_uses_native_transport_and_preserves_path_and_host(self):
        profile = {**TROJAN, 'network': 'ws', 'ws-opts': {
            'path': '/upgrade', 'headers': {'host': 'cdn.example', 'X-Example': 'present'},
            'v2ray-http-upgrade': True,
        }}
        original = copy.deepcopy(profile)
        expected = {'path': '/upgrade', 'host': 'cdn.example', 'headers': {'X-Example': 'present'}}
        xray = convert(profile, 'xray')['streamSettings']
        sing_box = convert(profile, 'sing-box')['transport']
        self.assertEqual(xray['network'], 'httpupgrade')
        self.assertEqual(xray['httpupgradeSettings'], expected)
        self.assertNotIn('wsSettings', xray)
        self.assertEqual(sing_box, {'type': 'httpupgrade', **expected})
        self.assertEqual(profile, original)

    def test_httpupgrade_fast_open_is_not_silently_discarded(self):
        profile = {**TROJAN, 'network': 'ws', 'ws-opts': {
            'v2ray-http-upgrade': True, 'v2ray-http-upgrade-fast-open': True,
        }}
        for engine in ('xray', 'sing-box'):
            with self.subTest(engine=engine), self.assertRaisesRegex(ValueError, 'Fast Open'):
                convert(profile, engine)

    def test_sing_box_websocket_keeps_early_data(self):
        transport = convert({**TROJAN, 'network': 'ws', 'ws-opts': {
            'path': '/ws', 'max-early-data': 1024, 'early-data-header-name': 'Sec-WebSocket-Protocol',
        }}, 'sing-box')['transport']
        self.assertEqual(transport, {'type': 'ws', 'path': '/ws', 'max_early_data': 1024,
                                     'early_data_header_name': 'Sec-WebSocket-Protocol'})

    def test_xhttp_mode_path_host_and_alpn(self):
        options = {'mode': 'packet-up', 'path': '/xhttp', 'host': 'cdn.example'}
        profile = {**VLESS, 'network': 'xhttp', 'alpn': ['h2'], 'xhttp-opts': options}
        stream = convert(profile, 'xray')['streamSettings']
        self.assertEqual(stream['xhttpSettings'], options)
        self.assertEqual(stream['tlsSettings']['alpn'], ['h2'])
        with self.assertRaisesRegex(ValueError, 'x-padding-bytes'):
            convert({**profile, 'xhttp-opts': {**options, 'x-padding-bytes': '100-1000'}}, 'xray')
        with self.assertRaisesRegex(ValueError, 'xhttp'):
            convert(profile, 'sing-box')

    def test_hysteria2_uses_distinct_authentication_and_salamander_passwords(self):
        profile = {**TROJAN, 'type': 'hysteria2', 'alpn': ['h3'],
                   'obfs': 'salamander', 'obfs-password': 'test-mask'}
        output = convert(profile, 'sing-box')
        self.assertEqual(output['password'], 'test-auth')
        self.assertEqual(output['obfs'], {'type': 'salamander', 'password': 'test-mask'})
        self.assertEqual(output['tls']['alpn'], ['h3'])
        with self.assertRaisesRegex(ValueError, 'Salamander'):
            convert({**profile, 'obfs-password': ''}, 'sing-box')
        for engine in ('xray', 'sing-box'):
            with self.subTest(engine=engine), self.assertRaisesRegex(ValueError, 'tuic'):
                convert({**profile, 'type': 'tuic'}, engine)


if __name__ == '__main__':
    unittest.main()
