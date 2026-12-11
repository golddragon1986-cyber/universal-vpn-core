import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))
from vpn_clients import convert


class SingBoxVMessTests(unittest.TestCase):
    def test_only_resolve_auto_for_sing_box(self):
        for network in ('tcp','ws'):
            for cipher in ('auto','aes-128-gcm','chacha20-poly1305'):
                with self.subTest(network=network,cipher=cipher):
                    profile=dict(name='node', type='vmess', server='test.invalid', port=443,
                                 uuid='00000000-0000-4000-8000-000000000001', network=network,
                                 cipher=cipher, tls=True, alterId=0)
                    output=convert(profile,'sing-box')
                    expected='aes-128-gcm' if cipher=='auto' else cipher
                    self.assertEqual(output['security'],expected)
                    self.assertEqual(convert(profile,'mihomo')['cipher'],cipher)
                    xray=convert(profile,'xray')
                    self.assertEqual(xray['settings']['vnext'][0]['users'][0]['security'],cipher)
                    self.assertEqual(profile['cipher'],cipher)
