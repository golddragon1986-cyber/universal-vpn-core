import base64
import copy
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

    def test_refresh_reapplies_edits_on_provider_change_and_records_conflicting_paths(self):
        db = self.database()
        node = db['nodes'][0]
        provider = node['connection']
        edited = {**provider, 'password': SECRET}
        node.update(connection_provider=provider, connection=edited, proxy=edited)
        incoming = {**provider, 'name': 'Old', 'password': 'new-source-password', 'udp': False}

        message, old, updated, before_apply = self.refresh_feed(json.dumps([incoming]), db=db)
        refreshed, = updated['nodes']

        self.assertEqual(refreshed['proxy']['name'], provider['name'])
        self.assertEqual(refreshed['connection']['password'], SECRET)
        self.assertIs(refreshed['connection']['udp'], False)
        self.assertEqual(refreshed['connection_provider'], {**incoming, 'name': provider['name']})
        self.assertEqual(refreshed['connection_conflicts'], ['/password'])
        self.assertEqual(refreshed['source_key'], subscriptions.identity(incoming))
        self.assertEqual(old['nodes'][0]['connection_provider'], provider)
        self.assertNotIn(SECRET, message)
        before_apply.assert_called_once()

    def test_refresh_retains_an_edited_connection_that_provider_removes(self):
        db = self.database()
        node = db['nodes'][0]
        provider = node['connection']
        edited = {**provider, 'password': 'local-password'}
        node.update(connection_provider=provider, connection=edited, proxy=edited)
        incoming = {**provider, 'name': 'New', 'port': 8443}

        _, _, updated, _ = self.refresh_feed(json.dumps([incoming]), db=db)
        saved, new = updated['nodes']

        self.assertTrue(saved['stale'])
        self.assertEqual(saved['connection'], edited)
        self.assertEqual(new['connection']['port'], 8443)

    def test_protected_edited_connection_promotes_only_checked_merged_candidate(self):
        db = self.database()
        node = db['nodes'][0]
        provider = node['connection']
        edited = {**provider, 'password': 'local-password'}
        node.update(balance=True, connection_provider=provider, connection=edited, proxy=edited)
        incoming = {**provider, 'name': 'Old', 'port': 8443}
        snapshots = [db]
        with ExitStack() as stack:
            stack.enter_context(patch.object(subscriptions, 'fetch', return_value=(json.dumps([incoming]), {}, {})))
            stack.enter_context(patch.object(subscriptions, 'pinned_channels', return_value=set()))
            stack.enter_context(patch.object(subscriptions.manager, 'read', side_effect=lambda: snapshots[-1]))
            stack.enter_context(patch.object(subscriptions.manager, 'save',
                                             side_effect=lambda new: snapshots.append(copy.deepcopy(new))))
            stack.enter_context(patch.object(subscriptions.manager, 'sync'))
            stack.enter_context(patch.object(subscriptions.clients, 'binary', return_value=True))
            stack.enter_context(patch.object(subscriptions.clients, 'validate'))
            ready = stack.enter_context(patch.object(subscriptions, 'replacement_ready', return_value=True))
            subscriptions.refresh('sid')

        staged, = [item for item in snapshots[1]['nodes'] if item.get('replacement_for')]
        self.assertEqual(staged['connection']['password'], 'local-password')
        self.assertEqual(staged['connection']['port'], 8443)
        self.assertFalse(staged['balance'])
        promoted, = snapshots[-1]['nodes']
        self.assertEqual(promoted['proxy']['name'], provider['name'])
        self.assertTrue(promoted['balance'])
        self.assertEqual(promoted['connection']['port'], 8443)
        self.assertEqual(promoted['connection']['password'], 'local-password')
        ready.assert_called_once()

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
