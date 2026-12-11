import copy
import json
import sys
import unittest
from contextlib import ExitStack
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import proxy_manager
import router_routes
import vpn_clients as clients
import vpn_editor
import vpn_subscriptions as subs
from vpn_import import parse


WG, = parse('[Interface]\nPrivateKey = private\nAddress = 10.1.2.3/32, fd00::3/128\n'
            'MTU = 1380\nDNS = 10.1.2.1,10.1.2.2\n[Peer]\nPublicKey = public\n'
            'Endpoint = [2001:db8::1]:51820\nPresharedKey = shared\nPersistentKeepalive = 25\n'
            'AllowedIPs = 0.0.0.0/0, ::/0', name='WG')
TUIC = {'name': 'TUIC', 'type': 'tuic', 'server': 'vpn.example', 'port': 443,
        'uuid': '11111111-2222-4333-8444-555555555555', 'password': 'secret'}


def build(p, cfg=None, port=None):
    node = {'proxy': p, 'client_ports': {'sing-box': port}}
    return clients.build_external(node, 'sing-box', cfg={} if cfg is None else cfg)[1]


class WireGuardTests(unittest.TestCase):
    def test_wireguard_import_to_native_clients(self):
        p = {**WG, 'reserved': 'AQID'}
        original = copy.deepcopy(p)
        sb = clients.convert(p, 'sing-box')
        self.assertEqual(sb, {
            'type': 'wireguard', 'system': False, 'private_key': 'private', 'mtu': 1380,
            'address': ['10.1.2.3/32', 'fd00::3/128'],
            'peers': [{'address': '2001:db8::1', 'port': 51820, 'public_key': 'public',
                       'allowed_ips': ['0.0.0.0/0', '::/0'], 'pre_shared_key': 'shared',
                       'persistent_keepalive_interval': 25, 'reserved': [1, 2, 3]}]})
        xr = clients.convert(p, 'xray')
        self.assertEqual(xr, {'protocol': 'wireguard', 'settings': {
            'noKernelTun': True, 'secretKey': 'private', 'address': ['10.1.2.3', 'fd00::3'],
            'mtu': 1380, 'reserved': [1, 2, 3], 'remoteDNS': ['10.1.2.1', '10.1.2.2'],
            'peers': [{'endpoint': '[2001:db8::1]:51820', 'publicKey': 'public', 'preSharedKey': 'shared',
                       'keepAlive': 25, 'allowedIPs': ['0.0.0.0/0', '::/0']}]}})
        self.assertEqual(p, original)

    def test_no_invented_dns_or_ipv6_route(self):
        p, = parse('wg://private@wg.example:51820?address=10.1.2.3&publickey=public')
        cfg = build(p)
        self.assertNotIn('dns', cfg)
        self.assertEqual(cfg['route']['rules'][0]['strategy'], 'ipv4_only')
        self.assertEqual(cfg['endpoints'][0]['peers'][0]['allowed_ips'], ['0.0.0.0/0'])
        xr = clients.convert(p, 'xray')
        self.assertNotIn('remoteDNS', xr['settings'])
        self.assertEqual(xr['targetStrategy'], 'ForceIPv4')
        self.assertEqual(xr['settings']['peers'][0]['endpoint'], 'wg.example:51820')

    def test_rejects_awg_and_invalid_or_lossy_options(self):
        for engine in ('sing-box','xray'):
            for extra in ({'amnezia-wg-option': {'version': 2}}, {'amnezia-wg-option': {'version': 3}},
                          {'amnezia-wg-option': {}}, {'reserved': [1, 2, 256]}, {'reserved': 'wrong'},
                          {'reserved': [1, True, 2]}, {'allowed-ips': []}, {'dns': ['https://dns.example']},
                          {'persistent-keepalive': -1}, {'ip': 'not-ip'}, {'mtu': True}, {'peers': []},
                          {'dialer-proxy': 'other'}, {'public-key': ''}):
                p = {**WG, **extra}
                with self.subTest(engine=engine, fields=list(extra)), self.assertRaises(ValueError):
                    clients.convert(p, engine)
                self.assertEqual(clients.convert(p, 'mihomo'), p)

    def test_two_peers_with_different_reserved_bytes(self):
        peer = {'server': 'vpn.example', 'port': 443, 'public-key': 'key', 'reserved': [1,2,3]}
        p = {**WG, 'peers': [{**peer, 'allowed-ips': ['0.0.0.0/0']},
                             {**peer, 'allowed-ips': ['::/0'], 'public-key': 'key2', 'reserved': [4,5,6]}]}
        self.assertEqual(clients.convert(p, 'sing-box')['peers'][1]['reserved'], [4,5,6])
        with self.assertRaisesRegex(ValueError, 'reserved'):
            clients.convert(p, 'xray')
        p['peers'][1]['reserved'] = [1,2,3]
        self.assertEqual(len(clients.convert(p, 'xray')['settings']['peers']), 2)

    def test_mixed_config_does_not_redirect_other_inbounds_or_duplicate_tags(self):
        admin = {'dns': {'servers': [{'tag': 'mine', 'type': 'local'}], 'final': 'mine'},
                 'route': {'rules': [], 'default_domain_resolver': 'mine'}}
        base = build(TUIC, admin)
        cfg = build(WG, base, 18200)
        self.assertEqual(cfg['inbounds'][-1]['listen_port'], 18201)
        self.assertEqual(cfg['outbounds'], base['outbounds'])
        self.assertEqual(cfg['dns']['final'], 'mine')
        self.assertEqual(cfg['route']['default_domain_resolver'], 'mine')
        tag = cfg['endpoints'][0]['tag']
        self.assertEqual(cfg['route']['rules'][-1]['outbound'], tag)
        self.assertTrue(all(x['detour'] == tag for x in cfg['dns']['servers'][1:]))
        self.assertTrue(all(x['inbound'] == [tag] for x in cfg['dns']['rules']))
        self.assertEqual(build(WG, cfg), cfg)
        changed = build({**WG, 'dns': ['10.1.2.9']}, cfg)
        self.assertEqual(len(changed['dns']['servers']), 2)
        self.assertNotIn('10.1.2.1', json.dumps(changed))
        self.assertNotIn('rules',changed['dns'])
        self.assertEqual(changed['route']['rules'][-2]['server'], changed['dns']['servers'][1]['tag'])
        cleaned = clients.without_bridges('sing-box', changed, ['WG'])
        self.assertEqual(cleaned['dns'], base['dns'])
        self.assertEqual(cleaned['route'], base['route'])
        self.assertFalse(cleaned['endpoints'])
        replaced = build({**TUIC, 'name': 'WG'}, changed)
        self.assertFalse(replaced['endpoints'])
        self.assertEqual(len(replaced['outbounds']), 2)
        self.assertEqual(replaced['dns'],base['dns'])

    def test_peer_addresses_are_protected_for_routeros(self):
        with TemporaryDirectory() as tmp, patch.object(router_routes,'ROOT',Path(tmp)):
            directory = Path(tmp)/'clients'
            directory.mkdir()
            src = {**WG, 'server': '203.0.113.11'}
            (directory/'sing-box.json').write_text(json.dumps(build(src)))
            out = clients.convert({**src, 'server': '203.0.113.12'}, 'xray')
            (directory/'panel-xray.json').write_text(json.dumps({'outbounds':[out]}))
            self.assertEqual(set(router_routes.server_ips()), {'203.0.113.11','203.0.113.12'})


class ExternalLifecycleTests(unittest.TestCase):
    def setUp(self):
        stack = ExitStack()
        self.addCleanup(stack.close)
        directory = Path(stack.enter_context(TemporaryDirectory()))
        stack.enter_context(patch.multiple(clients, SB=directory/'sb.json', XR=directory/'xr.json'))
        for method in ('validate','ensure_runtime','pause_unused','reload_sb','binary'):
            stack.enter_context(patch.object(clients, method, return_value=True))
        def write(path, data, mode):
            path.write_bytes(data)
        for mod in (clients, subs):
            stack.enter_context(patch.object(mod,'write',side_effect=write))
        self.db = {'nodes': [], 'subscriptions': {'sid': {'name':'Test','engine':'sing-box',
                   'profile':'standard', 'url':'https://example.test/fixture'}}}
        stack.enter_context(patch.object(proxy_manager, 'read', side_effect=lambda: copy.deepcopy(self.db)))
        stack.enter_context(patch.object(proxy_manager, 'save', side_effect=lambda d: self.db.update(copy.deepcopy(d))))
        stack.enter_context(patch.object(proxy_manager, 'sync'))
        stack.enter_context(patch.object(subs, 'pinned_channels', return_value=set()))

    def test_switch_wg_between_all_three_clients_and_keep_canonical_keys(self):
        self.db['nodes'].append({'proxy':WG, 'balance':False})
        vpn_editor.update('WG', {'profile':[json.dumps(WG)],'client':['sing-box']})
        self.assertEqual(json.loads(clients.SB.read_bytes())['endpoints'][0]['private_key'],'private')
        self.assertEqual(self.db['nodes'][0]['proxy']['type'], 'socks5')
        clients.select('WG','xray')
        self.assertFalse(clients.SB.exists())
        self.assertEqual(json.loads(clients.XR.read_bytes())['outbounds'][0]['protocol'],'wireguard')
        vpn_editor.update('WG', {'profile':[json.dumps(WG)],'client':['mihomo']})
        self.assertFalse(clients.XR.exists())
        self.assertEqual(self.db['nodes'][0]['proxy'], WG)

    def test_mixed_subscription_refresh_updates_peer_and_removes_obsolete_bridge(self):
        def refresh(*nodes):
            return subs.refresh('sid', _fetched=(list(nodes), {}, {}))
        refresh(TUIC, WG, {**WG, 'name':'AWG', 'port':47125, 'amnezia-wg-option':{'version':3}})
        self.assertEqual(len(self.db['nodes']), 2)
        initial = json.loads(clients.SB.read_bytes())
        self.assertEqual(len(initial['endpoints']), 1)
        refresh(TUIC, {**WG,'public-key':'rotated'})
        updated = json.loads(clients.SB.read_bytes())
        self.assertEqual(updated['endpoints'][0]['peers'][0]['public_key'],'rotated')
        self.assertEqual(updated['inbounds'],initial['inbounds'])
        refresh(TUIC)
        cfg = json.loads(clients.SB.read_bytes())
        self.assertEqual(len(cfg['outbounds']),1)
        self.assertFalse(cfg['endpoints'])
        self.assertNotIn('dns', cfg)
        self.assertNotIn('private', json.dumps(cfg))

    def test_subscription_retires_last_endpoint_when_only_mihomo_nodes_remain(self):
        subs.refresh('sid', _fetched=([WG], {}, {}))
        self.assertTrue(clients.SB.exists())
        self.db['subscriptions']['sid']['engine'] = 'mihomo'
        subs.refresh('sid', _fetched=([TUIC], {}, {}))
        self.assertFalse(clients.SB.exists())
        self.assertEqual(self.db['nodes'][0]['proxy']['type'], 'tuic')

    def test_rejected_client_switch_keeps_working_wireguard_configuration(self):
        self.db['nodes'].append({'proxy': WG, 'balance': False})
        clients.select('WG', 'sing-box')
        before = copy.deepcopy(self.db)
        config = clients.SB.read_bytes()
        clients.validate.side_effect = ValueError('rejected')
        with self.assertRaisesRegex(ValueError, 'rejected'):
            clients.select('WG', 'xray')
        self.assertEqual(self.db, before)
        self.assertEqual(clients.SB.read_bytes(), config)
        self.assertFalse(clients.XR.exists())
