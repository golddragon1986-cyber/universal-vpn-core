import copy
import sys
import unittest
from pathlib import Path


PANEL = Path(__file__).resolve().parents[1] / 'vendor' / 'panel' / 'panel'
sys.path.insert(0, str(PANEL))

from vpn_clients import build_external, convert
from vpn_import import parse


USER = 'de305d54-75b4-431b-adb2-eb6b9e546014'
TUIC = {'name': 'Node', 'type': 'tuic', 'server': 'vpn.example', 'port': 443,
        'uuid': USER, 'password': 'test-auth', 'udp': True}


class TuicConversionTests(unittest.TestCase):
    def test_imported_tuic_v5_uses_native_sing_box_outbound(self):
        profile, = parse(f'tuic://{USER}:abc%3Adef@vpn.example:8443?congestion_control=bbr'
                         '&udp_relay_mode=native&alpn=h3&allow_insecure=0')
        original = copy.deepcopy(profile)
        _, config, port = build_external({'proxy': profile}, 'sing-box', cfg={})
        out, = config['outbounds']
        self.assertEqual(out['tag'], config['route']['rules'][0]['outbound'])
        self.assertEqual(config['inbounds'][0]['listen_port'], port)
        self.assertEqual({k: v for k, v in out.items() if k != 'tag'}, {
            'type': 'tuic', 'server': 'vpn.example', 'server_port': 8443, 'uuid': USER,
            'password': 'abc:def', 'congestion_control': 'bbr', 'udp_relay_mode': 'native',
            'tls': {'enabled': True, 'server_name': 'vpn.example', 'alpn': ['h3']},
        })
        self.assertEqual(profile, original)

    def test_explicit_quic_and_tls_options_are_preserved(self):
        profile = {**TUIC, 'sni': 'edge.example', 'alpn': ['h3', 'test'], 'skip-cert-verify': True,
                   'disable-sni': True, 'udp-relay-mode': 'quic', 'congestion-controller': 'new_reno',
                   'heartbeat-interval': 2500, 'reduce-rtt': True}
        out = convert(profile, 'sing-box')
        self.assertEqual(out['tls'], {'enabled': True, 'server_name': 'edge.example', 'insecure': True,
                                     'disable_sni': True, 'alpn': ['h3', 'test']})
        self.assertEqual(out['udp_relay_mode'], 'quic')
        self.assertEqual(out['congestion_control'], 'new_reno')
        self.assertEqual(out['heartbeat'], '2500ms')
        self.assertIs(out['zero_rtt_handshake'], True)
        out['tls']['alpn'].append('changed')
        self.assertEqual(profile['alpn'], ['h3', 'test'])

    def test_implicit_tls_and_empty_editor_values(self):
        profile = {**TUIC, 'token': '', 'sni': '', 'servername': 'tls.example',
                   'congestion-controller': '', 'reduce-rtt': False}
        out = convert(profile, 'sing-box')
        self.assertEqual(out['tls'], {'enabled': True, 'server_name': 'tls.example', 'alpn': ['h3']})
        self.assertEqual(out['udp_relay_mode'], 'native')
        self.assertIs(out['zero_rtt_handshake'], False)
        self.assertNotIn('congestion_control', out)
        self.assertNotIn('token', out)

    def test_rejects_v4_bad_auth_and_lossy_conversions(self):
        for extra in ({'token': 'v4-only'}, {'uuid': 'not-a-uuid'}, {'uuid': None}, {'password': ''},
                      {'tls': False}, {'alpn': 'h3'}, {'alpn': ['']}, {'skip-cert-verify': 'false'},
                      {'disable-sni': 1}, {'reduce-rtt': '0'}, {'heartbeat-interval': -1},
                      {'heartbeat-interval': True}, {'udp-relay-mode': 'stream'},
                      {'congestion-controller': 'unsupported'}, {'request-timeout': 12000},
                      {'fingerprint': 'pin'}, {'network': 'ws'}):
            profile = {**TUIC, **extra}
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                convert(profile, 'sing-box')
        self.assertEqual(convert(TUIC, 'mihomo'), TUIC)
        with self.assertRaisesRegex(ValueError, '(?i)tuic'):
            convert(TUIC, 'xray')


if __name__ == '__main__':
    unittest.main()
