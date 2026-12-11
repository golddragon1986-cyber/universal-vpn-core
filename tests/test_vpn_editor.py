import copy
import html
import json
import re
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import proxy_manager
import vpn_clients
import vpn_editor
from vpn_editor_schema import schemas
from vpn_import import TYPES


NAME = 'test-connection'
PROFILE = {
    'name': NAME, 'type': 'vless', 'server': 'example.org', 'port': 443,
    'uuid': '12345678-1234-4234-8234-123456789abc', 'network': 'xhttp', 'tls': True,
    'xhttp-opts': {'path': '/old', 'mode': 'packet-up', 'unexposed': [False, 0, []]},
}


class VpnEditorTests(unittest.TestCase):
    def setUp(self):
        self.node = {'proxy': copy.deepcopy(PROFILE), 'source_key': 'provider-hash',
                     'subscription': 'testarm', 'balance': False}
        self.database = {'nodes': [self.node], 'subscriptions': {'testarm': {'name': 'testARM'}}}
        for owner, method, result in (
            (proxy_manager, 'read', self.database), (proxy_manager, 'save', None),
            (proxy_manager, 'sync', None), (vpn_clients, 'binary', 'mihomo'),
            (vpn_clients, 'validate', None),
        ):
            replacement = patch.object(owner, method, return_value=result)
            mock = replacement.start()
            self.addCleanup(replacement.stop)
            setattr(self, method, mock)

    def test_both_tabs_render_the_entire_profile_and_escape_raw_json(self):
        self.node['proxy']['extension'] = '</textarea><script>unexpected</script>'
        page = vpn_editor.render(self.node)
        self.assertIn('data-editor-tab="fields"', page)
        self.assertIn('data-editor-tab="json"', page)
        self.assertIn('role="tabpanel"', page)
        raw = re.search(r'<textarea name="profile"[^>]+>(.*?)</textarea>', page, re.S).group(1)
        self.assertEqual(json.loads(html.unescape(raw)), self.node['proxy'])
        self.assertNotIn('<script>unexpected</script>', page)
        self.assertEqual(set(schemas()), {'vless', 'vmess', 'trojan', 'ss', 'hysteria2', 'tuic', 'wireguard'})

    def test_json_is_available_for_every_type_and_preserves_a_native_outbound(self):
        for kind in TYPES:
            with self.subTest(kind=kind):
                node = {'proxy': {**PROFILE, 'type': kind}}
                page = vpn_editor.render(node)
                self.assertIn('data-editor-tab="json"', page)
                raw = re.search(r'<textarea name="profile"[^>]+>(.*?)</textarea>', page, re.S).group(1)
                self.assertEqual(vpn_editor.editor_json(html.unescape(raw), NAME), node['proxy'])
        native = {**PROFILE, 'xray_outbound': {'protocol': 'vless', 'settings': {'vnext': [{'users': []}]}}}
        self.assertEqual(vpn_editor.editor_json(json.dumps(native), NAME), native)

    def test_saving_vless_json_preserves_unexposed_keys_and_provider_identity(self):
        edited = copy.deepcopy(PROFILE)
        edited['xhttp-opts']['path'] = '/new'
        edited['xhttp-opts']['future'] = {'keep': False, 'count': 0, 'paths': []}
        data = {'profile': [json.dumps(edited)], 'client': ['mihomo'],
                'profile_revision': [vpn_editor.revision(PROFILE, 'mihomo')]}
        vpn_editor.update(NAME, data)
        saved = self.save.call_args.args[0]['nodes'][0]
        self.assertEqual(saved['connection'], edited)
        self.assertEqual(saved['proxy'], edited)
        self.assertEqual(saved['connection_provider'], PROFILE)
        self.assertEqual(saved['source_key'], 'provider-hash')
        self.assertEqual(self.node['proxy'], PROFILE)
        self.validate.assert_called_once_with('mihomo', {'proxies': [edited], 'rules': ['MATCH,DIRECT']})

    def test_reality_fields_are_hidden_for_sing_box_but_kept_when_switching_back(self):
        fields = {'.'.join(item['path']): item for group in schemas()['vless'] for item in group['fields']}
        for key in ('spider-x', 'support-x25519mlkem768'):
            self.assertNotIn('sing-box', fields['reality-opts.' + key]['engines'])
        profile = {**PROFILE, 'network': 'tcp', 'reality-opts': {
            'public-key': 'key', 'short-id': 'abcd', 'spider-x': '/path', 'support-x25519mlkem768': True,
        }}
        del profile['xhttp-opts']
        self.node['proxy'] = profile
        self.assertIn('<option value="sing-box">', vpn_editor.render(self.node))
        with TemporaryDirectory() as tmp, patch.multiple(
            vpn_clients, SB=Path(tmp) / 'sing-box.json', write=Mock(), reload_sb=Mock(return_value=True),
            users=Mock(return_value=[NAME]),
        ):
            vpn_editor.update(NAME, {'profile': [json.dumps(profile)], 'client': ['sing-box']})
            output = self.validate.call_args.args[1]['outbounds'][0]
            self.assertEqual(output['tls']['reality'], {'enabled': True, 'public_key': 'key', 'short_id': 'abcd'})
            self.read.return_value = self.save.call_args.args[0]
            saved = self.read.return_value['nodes'][0]
            self.assertEqual(vpn_editor.editor_profile(saved), profile)
            self.assertNotIn('connection_provider', saved)
            vpn_editor.update(NAME, {'profile': [json.dumps(vpn_editor.editor_profile(saved))], 'client': ['mihomo']})
            self.assertEqual(self.save.call_args.args[0]['nodes'][0]['proxy'], profile)

    def test_xray_salamander_fields_and_original_profile_survive_editor_save(self):
        fields = {item['path'][0]: item for group in schemas()['hysteria2'] for item in group['fields']}
        for key in ('obfs', 'obfs-password'):
            self.assertIn('xray', fields[key].get('engines', vpn_clients.NAMES))
        self.assertIn([[None, ''], [['obfs'], ['obfs-password']]], fields['obfs']['clear'])
        profile = {'name': NAME, 'type': 'hysteria2', 'server': 'vpn.example', 'port': 443,
                   'password': 'auth', 'obfs': 'salamander', 'obfs-password': 'mask', 'alpn': ['h3']}
        self.node['proxy'] = profile
        self.assertIn('<option value="xray">', vpn_editor.render(self.node))
        with TemporaryDirectory() as tmp, patch.multiple(
            vpn_clients, XR=Path(tmp) / 'xray.json', write=Mock(), ensure_runtime=Mock(), users=Mock(return_value=[NAME]),
        ):
            vpn_editor.update(NAME, {'profile': [json.dumps(profile)], 'client': ['xray']})
        saved = self.save.call_args.args[0]['nodes'][0]
        self.assertEqual(vpn_editor.editor_profile(saved), profile)
        self.assertEqual(saved['client'], 'xray')
        self.assertEqual(self.validate.call_args.args[1]['outbounds'][0]['protocol'], 'hysteria')

    def test_invalid_profiles_do_not_reach_validation_or_save(self):
        for source in ('[]', '{"name":"changed","type":"vless"}', '{"name":"test-connection"}',
                       '{"name":"test-connection","type":"vless","port":1,"port":2}',
                       '{"name":"test-connection","type":"vless","port":1e500}'):
            with self.subTest(source=source), self.assertRaises(ValueError):
                vpn_editor.update(NAME, {'profile': [source], 'client': ['mihomo']})
        self.validate.assert_not_called()
        self.save.assert_not_called()

    def test_stale_dialog_cannot_replace_the_latest_profile(self):
        self.node['proxy']['port'] = 444
        data = {'profile': [json.dumps(PROFILE)], 'client': ['mihomo'],
                'profile_revision': [vpn_editor.revision(PROFILE, 'mihomo')]}
        with self.assertRaisesRegex(ValueError, 'после открытия'):
            vpn_editor.update(NAME, data)
        self.save.assert_not_called()

    def test_reset_restores_the_latest_provider_snapshot(self):
        edited = copy.deepcopy(PROFILE)
        edited['xhttp-opts']['path'] = '/local'
        upstream = copy.deepcopy(PROFILE)
        upstream['xhttp-opts']['path'] = '/provider'
        self.node.update(connection=edited, connection_provider=upstream, connection_conflicts=['/xhttp-opts/path'])
        page = vpn_editor.render(self.node)
        self.assertIn('name="reset_provider"', page)
        self.assertIn('/xhttp-opts/path', page)
        data = {'reset_provider': ['1'], 'profile': ['invalid pending draft'], 'client': ['xray'],
                'profile_revision': [vpn_editor.revision(edited, 'mihomo', upstream)]}
        vpn_editor.update(NAME, data)
        saved = self.save.call_args.args[0]['nodes'][0]
        self.assertEqual(saved['connection'], upstream)
        self.assertEqual(saved['client'], 'mihomo')
        self.assertNotIn('connection_provider', saved)
        self.assertNotIn('connection_conflicts', saved)

    def test_keep_current_node_after_kernel_rejection_or_apply_failure(self):
        edited = copy.deepcopy(PROFILE)
        edited['port'] = 444
        data = {'profile': [json.dumps(edited)], 'client': ['mihomo']}
        self.validate.side_effect = ValueError('bad config')
        with self.assertRaisesRegex(ValueError, 'bad config'):
            vpn_editor.update(NAME, data)
        self.save.assert_not_called()
        self.validate.side_effect = None
        self.sync.side_effect = [OSError('configuration reload failed'), None]
        with self.assertRaisesRegex(ValueError, 'предыдущая конфигурация восстановлена'):
            vpn_editor.update(NAME, data)
        self.assertEqual(self.save.call_count, 2)
        self.assertEqual(self.save.call_args.args[0], self.database)


if __name__ == '__main__':
    unittest.main()
