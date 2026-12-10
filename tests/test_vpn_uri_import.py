import base64
import json
import sys
import unittest
from pathlib import Path
from urllib.parse import quote, urlencode

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

from vpn_import import parse


IDENTITY = '12345678-1234-4234-8234-123456789abc'


def vless(options):
    return 'vless://' + IDENTITY + '@server.example:443?' + urlencode(options)


class VpnUriImportTests(unittest.TestCase):
    def test_xhttp_retains_transport_and_tls(self):
        extra = json.dumps({'mode': 'packet-up', 'xPaddingBytes': '50-110', 'noGRPCHeader': True,
                            'sessionIDPlacement': 'path'})
        node, = parse(vless({'type': 'xhttp', 'security': 'tls', 'host': 'cdn.example',
                             'path': '/relay%2Ftenant', 'mode': 'packet-up', 'extra': extra,
                             'sni': 'edge.example', 'alpn': 'h2,http/1.1', 'insecure': '0'}))
        self.assertEqual(node['network'], 'xhttp')
        self.assertEqual(node['xhttp-opts'], {'path': '/relay%2Ftenant', 'host': 'cdn.example',
                                             'mode': 'packet-up', 'x-padding-bytes': '50-110',
                                             'no-grpc-header': True, 'session-placement': 'path'})
        self.assertEqual(node['servername'], 'edge.example')
        self.assertEqual(node['alpn'], ['h2', 'http/1.1'])
        self.assertIs(node['skip-cert-verify'], False)

    def test_xhttp_extra_can_supply_mode_and_cannot_conflict_with_plain_mode(self):
        opts = {'type': 'xhttp', 'extra': '{"mode":"stream-up"}'}
        self.assertEqual(parse(vless(opts))[0]['xhttp-opts']['mode'], 'stream-up')
        opts['mode'] = 'packet-up'
        with self.assertRaises(ValueError):
            parse(vless(opts))

    def test_httpupgrade_is_websocket_upgrade_with_its_path(self):
        node, = parse(vless({'type': 'httpupgrade', 'security': 'tls',
                             'path': '/upgrade', 'host': 'cdn.example'}))
        self.assertEqual(node['network'], 'ws')
        self.assertEqual(node['ws-opts'], {'path': '/upgrade', 'headers': {'Host': 'cdn.example'},
                                          'v2ray-http-upgrade': True})

    def test_existing_dragonet_reality_option_is_accepted(self):
        opts = {'security': 'reality', 'type': 'tcp', 'pbk': 'public-key', 'sid': 'abcd',
                'sni': 'edge.example', 'fp': 'chrome', 'spx': '/', 'support-x25519mlkem768': '1'}
        node, = parse(vless(opts))
        self.assertEqual(node['reality-opts']['public-key'], 'public-key')
        self.assertIs(node['reality-opts']['support-x25519mlkem768'], True)
        opts['support-x25519mlkem768'] = '0'
        self.assertIs(parse(vless(opts))[0]['reality-opts']['support-x25519mlkem768'], False)

    def test_vmess_grpc_and_trojan_tls_ws(self):
        payload = {'add': 'server.example', 'port': 443, 'id': IDENTITY, 'net': 'grpc',
                   'path': 'subscriber', 'tls': 'tls', 'alpn': 'h2', 'ps': 'gRPC'}
        link = 'vmess://' + base64.urlsafe_b64encode(json.dumps(payload).encode()).decode()
        vmess, trojan = parse(link + '\n' +
                              'trojan://abc%3Adef@server.example:443?security=tls&type=ws&'
                              'path=%2Ftrojan&host=edge.example&sni=cert.example&alpn=http%2F1.1')
        self.assertEqual(vmess['grpc-opts'], {'grpc-service-name': 'subscriber'})
        self.assertEqual(vmess['alpn'], ['h2'])
        self.assertEqual(trojan['password'], 'abc:def')
        self.assertEqual(trojan['sni'], 'cert.example')
        self.assertEqual(trojan['ws-opts'], {'path': '/trojan', 'headers': {'Host': 'edge.example'}})

    def test_shadowsocks_plain_and_2022_uri(self):
        key1 = base64.b64encode(b'a' * 16).decode()
        key2 = base64.b64encode(b'b' * 16).decode()
        legacy = base64.urlsafe_b64encode(b'chacha20-ietf-poly1305:plain%30').decode().rstrip('=')
        normal, modern = parse(f'ss://{legacy}@server.example:443?type=tcp\n'
                               f'ss://2022-blake3-aes-128-gcm:{quote(key1, safe="")}:{quote(key2, safe="")}'
                               '@server.example:8080?type=tcp')
        self.assertEqual(normal['cipher'], 'chacha20-ietf-poly1305')
        self.assertEqual(normal['password'], 'plain%30')
        self.assertEqual(modern['password'], key1 + ':' + key2)

    def test_hysteria_tuic_and_wireguard_options(self):
        nodes = parse(
            'hy2://abc%3Adef@server.example?security=tls&alpn=h3&obfs=salamander&obfs-password=mask\n'
            f'tuic://{IDENTITY}:abc%3Adef@server.example:443?udp_relay_mode=native&'
            'congestion_control=bbr&alpn=h3&allow_insecure=0\n'
            'wireguard://private@server.example:123?publickey=public&address=10.42.0.2%2F32%2Cfd42%3A%3A2%2F128&'
            'presharedkey=psk&mtu=1360&keepalive=25&dns=1.1.1.1')
        hy2, tuic, wg = nodes
        self.assertEqual((hy2['port'], hy2['alpn'], hy2['password'], hy2['obfs-password']),
                         (443, ['h3'], 'abc:def', 'mask'))
        self.assertEqual((tuic['uuid'], tuic['password'], tuic['congestion-controller'], tuic['udp-relay-mode']),
                         (IDENTITY, 'abc:def', 'bbr', 'native'))
        self.assertEqual((wg['ip'], wg['ipv6'], wg['mtu'], wg['persistent-keepalive']), ('10.42.0.2', 'fd42::2', 1360, 25))
        self.assertEqual((wg['private-key'], wg['public-key'], wg['pre-shared-key']), ('private', 'public', 'psk'))

    def test_base64_subscription_keeps_good_records_and_rejects_bad_transports(self):
        bad_vmess = base64.b64encode(b'{"add":"server.example","port":Infinity}').decode()
        mixed = (vless({'type': 'tcp'}) + '\nunknown://unsupported\n' +
                 vless({'type': 'unavailable'}) + '\nss://2022-blake3-aes-128-gcm:bad@server.example:443\n'
                 f'vmess://{bad_vmess}\ntrojan://password@server.example:443?security=tls&type=tcp')
        source = base64.b64encode(mixed.encode()).decode()
        skipped = []
        self.assertEqual([node['type'] for node in parse(source, skipped=skipped)], ['vless', 'trojan'])
        self.assertEqual(skipped, [2, 3, 4, 5])
        with self.assertRaises(ValueError):
            parse(source)
        with self.assertRaises(ValueError):
            parse(source, max_nodes=5, skipped=[])


if __name__ == '__main__':
    unittest.main()
