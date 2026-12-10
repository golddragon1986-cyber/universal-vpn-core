import base64
import json
import sys
import unittest
from contextlib import ExitStack
from pathlib import Path
from unittest.mock import Mock, patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import vpn_subscriptions as subscriptions


URI = 'vless://12345678-1234-1234-1234-123456789abc@new.example.test:443?security=tls#New'
SECRET = 'example-credentials-that-must-not-leak'
UNSUPPORTED = f'example-unknown://{SECRET}@invalid.example.test:443#Unknown'


def native(name, protocol='ss'):
    return {'name': name, 'type': protocol, 'server': 'old.example.test', 'port': 8888,
            'cipher': 'aes-128-gcm', 'password': 'synthetic-password'}


class PartialSubscriptionTests(unittest.TestCase):
    def test_imports_supported_records_from_plain_and_base64_uri_feeds(self):
        plain = '\n'.join([UNSUPPORTED, '# A comment', URI])
        encoded = base64.urlsafe_b64encode(plain.encode()).decode().rstrip('=')
        for source in (plain, encoded):
            with self.subTest(encoded=source == encoded):
                skipped = []
                node, = subscriptions.parse_response(source, 'mihomo', skipped=skipped)
                self.assertEqual(node['server'], 'new.example.test')
                self.assertEqual(len(skipped), 1)

    def test_keeps_valid_native_json_entries_among_invalid_records(self):
        skipped = []
        node, = subscriptions.parse_response(json.dumps({'proxies': [None, native('invalid', 'bad type'),
                                                                     native('valid')]}), 'mihomo', skipped=skipped)
        self.assertEqual(node, native('valid'))
        self.assertEqual(len(skipped), 2)

    def test_xray_json_imports_members_without_compiling_incomplete_profile(self):
        proxy = {'tag': 'healthy', 'protocol': 'vless',
                 'settings': {'vnext': [{'address': 'new.example.test', 'port': 443,
                                         'users': [{'id': '12345678-1234-1234-1234-123456789abc'}]}]}}
        feed = {'remarks': 'Profile', 'outbounds': [proxy, {'protocol': 'unsupported', 'tag': 'broken'},
                                                  {'protocol': 'freedom', 'tag': 'direct'}]}
        skipped, groups = [], []
        node, = subscriptions.parse_response(json.dumps(feed), 'mihomo', skipped=skipped, profile_groups=groups)
        self.assertEqual(node['server'], 'new.example.test')
        self.assertEqual(len(skipped), 1)
        self.assertEqual(groups, [])

    def test_refresh_retains_unmatched_connections_and_profiles_when_parse_is_partial(self):
        message, old, updated, before_apply = self.refresh_feed('\n'.join([URI, UNSUPPORTED]))
        self.assertEqual(updated['nodes'][0], old['nodes'][0])
        self.assertEqual(updated['nodes'][1]['proxy']['server'], 'new.example.test')
        self.assertEqual(updated['subscriptions']['sid']['provider_profiles'],
                         old['subscriptions']['sid']['provider_profiles'])
        self.assertIn('записей: 1', message)
        self.assertNotIn(SECRET, message)
        before_apply.assert_called_once()

    def test_core_rejection_isolates_the_bad_candidate_before_applying_anything(self):
        def validate(engine, config):
            if any(proxy.get('cipher') == 'unknown-core-cipher' for proxy in config['proxies']):
                raise ValueError(SECRET)

        bad = {**native('broken'), 'cipher': 'unknown-core-cipher'}
        good = {**native('ok'), 'server': 'ok.example.test'}
        message, old, updated, before_apply = self.refresh_feed(json.dumps([bad, good]), validate)
        self.assertEqual(updated['nodes'][0], old['nodes'][0])
        self.assertEqual(updated['nodes'][1]['proxy']['server'], 'ok.example.test')
        self.assertIn('записей: 1', message)
        self.assertNotIn(SECRET, message)
        before_apply.assert_called_once()

    def test_partial_import_reuses_same_endpoint_without_touching_an_unmatched_name(self):
        db = self.database()
        old = {'name': 'Subscription-Old', 'type': 'vless', 'server': 'OLD.example.test.', 'port': 443,
               'uuid': '12345678-1234-1234-1234-123456789abc', 'tls': True}
        matching = db['nodes'][0]
        matching.update(proxy=old, connection=old, source_label='Old', source_key=subscriptions.identity(old))
        other = {**old, 'name': 'Subscription-Other', 'port': 8443}
        db['nodes'].append({**matching, 'proxy': other, 'connection': other, 'source_key': subscriptions.identity(other)})
        incoming = {**old, 'name': 'Old', 'server': 'old.example.test', 'alpn': ['h2', 'http/1.1']}

        message, old, updated, before_apply = self.refresh_feed(json.dumps([None, incoming]), db=db)

        self.assertEqual(len(updated['nodes']), 2)
        self.assertEqual(updated['nodes'][0]['proxy']['name'], 'Subscription-Old')
        self.assertEqual(updated['nodes'][0]['connection']['alpn'], ['h2', 'http/1.1'])
        self.assertEqual(updated['nodes'][1], old['nodes'][1])
        self.assertIn('записей: 1', message)
        before_apply.assert_called_once()

    def test_all_unsupported_keeps_configuration_and_hides_credentials(self):
        before_apply = Mock()
        with (patch.object(subscriptions, 'fetch', return_value=(UNSUPPORTED, {}, {})),
              patch.object(subscriptions.manager, 'read', return_value=self.database()),
              patch.object(subscriptions.manager, 'save') as save,
              patch.object(subscriptions.manager, 'put') as put,
              patch.object(subscriptions.clients, 'binary', return_value=True)):
            with self.assertRaises(ValueError) as error:
                subscriptions.refresh('sid', before_apply=before_apply)
        self.assertNotIn(SECRET, str(error.exception))
        before_apply.assert_not_called()
        save.assert_not_called()
        put.assert_not_called()

    def refresh_feed(self, source, validate=None, *, db=None):
        if db is None:
            db = self.database()
        before_apply = Mock()
        with ExitStack() as stack:
            stack.enter_context(patch.object(subscriptions, 'fetch', return_value=(source, {}, {})))
            stack.enter_context(patch.object(subscriptions, 'pinned_channels', return_value=set()))
            stack.enter_context(patch.object(subscriptions.manager, 'read', return_value=db))
            save = stack.enter_context(patch.object(subscriptions.manager, 'save'))
            stack.enter_context(patch.object(subscriptions.manager, 'sync'))
            stack.enter_context(patch.object(subscriptions.clients, 'binary', return_value=True))
            stack.enter_context(patch.object(subscriptions.clients, 'validate', side_effect=validate))
            message = subscriptions.refresh('sid', before_apply=before_apply)
        save.assert_called_once()
        return message, db, save.call_args.args[0], before_apply

    def database(self):
        old = native('Subscription-Old')
        return {'nodes': [{'proxy': old, 'connection': old, 'client': 'mihomo', 'subscription': 'sid',
                           'balance': False, 'source_key': subscriptions.identity(old)}],
                'subscriptions': {'sid': {'name': 'Subscription', 'engine': 'mihomo', 'profile': 'standard',
                                          'url': 'https://example.test/fixture',
                                          'provider_profiles': [{'name': 'Existing profile'}]}}}


if __name__ == '__main__':
    unittest.main()
