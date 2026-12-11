import copy
import sys
import unittest
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / 'vendor' / 'panel' / 'panel'
sys.path.insert(0, str(PANEL))

from vpn_clients import build_external, convert, validate
from vpn_import import parse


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

    def test_xray_hysteria2_import_builds_quic_with_independent_udp_mask(self):
        profile, = parse('hy2://auth%3Atoken@vpn.example:8443?sni=edge.example&alpn=h3'
                         '&obfs=salamander&obfs-password=mask%2Btoken')
        original = copy.deepcopy(profile)
        _, config, port = build_external({'proxy': profile}, 'xray', cfg={})
        out, = config['outbounds']
        self.assertEqual(out['protocol'], 'hysteria')
        self.assertEqual(out['settings'], {'address': 'vpn.example', 'port': 8443, 'version': 2})
        self.assertEqual(out['streamSettings'], {
            'network': 'hysteria', 'security': 'tls',
            'tlsSettings': {'serverName': 'edge.example', 'alpn': ['h3']},
            'hysteriaSettings': {'version': 2, 'auth': 'auth:token'},
            'finalmask': {'udp': [{'type': 'salamander', 'settings': {'password': 'mask+token'}}]},
        })
        self.assertEqual(config['inbounds'][0]['port'], port)
        self.assertEqual(config['routing']['rules'][0]['outboundTag'], out['tag'])
        self.assertEqual(profile, original)

    def test_hysteria2_without_mask_and_legacy_empty_selector(self):
        profile, = parse('hysteria2://secret@vpn.example')
        for p in (profile, {**profile, 'obfs': ''}):
            stream = convert(p, 'xray')['streamSettings']
            self.assertEqual(stream['tlsSettings'], {'serverName': 'vpn.example', 'alpn': ['h3']})
            self.assertEqual(stream['hysteriaSettings']['auth'], 'secret')
            self.assertNotIn('finalmask', stream)
            self.assertNotIn('obfs', convert(p, 'sing-box'))

    def test_hysteria2_rejects_bad_auth_mask_or_unsupported_options(self):
        profile = {**TROJAN, 'type': 'hysteria2', 'alpn': ['h3']}
        for extra in ({'obfs': 'salamander'}, {'obfs-password': 'orphan'},
                      {'obfs': 'unknown', 'obfs-password': 'mask'}, {'obfs': 'salamander', 'obfs-password': ''},
                      {'password': ''}, {'skip-cert-verify': 'false'}, {'tls': False}, {'ports': '443,8443'}):
            for engine in ('xray', 'sing-box'):
                with self.subTest(engine=engine, extra=extra), self.assertRaises(ValueError):
                    convert({**profile, **extra}, engine)
        for extra in ({'network': 'ws'}, {'xray-finalmask': {'udp': []}}, {'reality-opts': {'public-key': 'key'}}):
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                convert({**profile, **extra}, 'xray')
        for engine in ('xray', 'sing-box'):
            with self.assertRaises(ValueError):
                convert({**TROJAN, 'obfs': 'salamander', 'obfs-password': 'mask'}, engine)

    def test_xray_rejects_removed_allow_insecure_before_installing_profile(self):
        profile, = parse('hy2://auth@vpn.example?insecure=1')
        cfg = build_external({'proxy': profile}, 'xray', cfg={})[1]
        self.assertTrue(cfg['outbounds'][0]['streamSettings']['tlsSettings']['allowInsecure'])
        result = CompletedProcess([], 23, b'The feature "allowInsecure" has been removed', b'')
        with TemporaryDirectory() as tmp, patch('vpn_clients.ROOT', Path(tmp)), \
                patch('vpn_clients.binary', return_value='xray'), patch('vpn_clients.subprocess.run', return_value=result):
            with self.assertRaisesRegex(ValueError, 'проверки сертификата'):
                validate('xray', cfg)
            self.assertEqual(list(Path(tmp).iterdir()), [])

    def test_sing_box_omits_only_unsupported_reality_options(self):
        profile = {**VLESS, 'servername': 'tls.example', 'flow': 'xtls-rprx-vision',
                   'client-fingerprint': 'chrome', 'reality-opts': {
                       'public-key': 'key', 'short-id': 'abcd', 'spider-x': '/start',
                       'support-x25519mlkem768': True, 'client-version': '26.11.9'}}
        original = copy.deepcopy(profile)
        out = convert(profile, 'sing-box')
        self.assertEqual(out['tls'], {
            'enabled': True, 'server_name': 'tls.example', 'utls': {'enabled': True, 'fingerprint': 'chrome'},
            'reality': {'enabled': True, 'public_key': 'key', 'short_id': 'abcd'},
        })
        self.assertEqual(out['flow'], profile['flow'])
        self.assertEqual(profile, original)
        self.assertEqual(convert(profile, 'mihomo'), original)
        with patch('vpn_clients.xray_mlkem_supported', return_value=True):
            self.assertEqual(convert(profile, 'xray')['streamSettings']['realitySettings']['spiderX'], '/start')
        profile['reality-opts']['unhandled'] = 1
        with self.assertRaisesRegex(ValueError, 'unhandled'):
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
            with self.subTest(engine=engine), self.assertRaisesRegex(ValueError, '(?i)tuic'):
                convert({**profile, 'type': 'tuic'}, engine)


if __name__ == '__main__':
    unittest.main()
