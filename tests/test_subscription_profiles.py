import json
import sys
import unittest
from pathlib import Path
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import vpn_subscriptions as subscriptions


def outbound(host, *, tag='proxy', transport='raw', security='tls'):
    return {
        'tag': tag, 'protocol': 'vless',
        'settings': {'vnext': [{'address': host, 'port': 443,
                               'users': [{'id': '12345678-1234-1234-1234-123456789abc'}]}]},
        'streamSettings': {'network': transport, 'security': security},
    }


def feed():
    return json.dumps([
        {'remarks': '🇸🇪 Север', 'outbounds': [outbound('a.example'), outbound('b.example', transport='xhttp')]},
        {'remarks': '🇫🇮 Резерв', 'outbounds': [outbound('a.example', tag='different-tag'),
                                                outbound('unmatched.example')]},
    ], ensure_ascii=False)


def database():
    sources = subscriptions.parse_response(feed(), 'xray')
    nodes = []
    for source, name in zip(sources[:2], ['Subscription-a', 'Subscription-b']):
        connection = {**source, 'name': name}
        nodes.append({'proxy': {'name': name}, 'connection': connection, 'subscription': 'sid', 'client': 'xray',
                      'source_key': subscriptions.identity(source), 'source_label': source['name'], 'balance': False})
    return {'subscriptions': {'sid': {'url': 'https://example.com', 'profile': 'happ', 'engine': 'xray'}},
            'nodes': nodes}


class SubscriptionProfilesTests(unittest.TestCase):
    def test_connection_details_describe_the_canonical_connection_instead_of_local_bridge(self):
        source = subscriptions.xray_vless(outbound("a.example", security="reality"), "Sweden", "xray")
        node = {"proxy": {"name": "sub-Sweden", "type": "socks5"}, "connection": source}
        self.assertEqual(subscriptions.connection_details(node), ("VLESS", "TCP", "REALITY", "JSON"))
        legacy = {"proxy": {"type": "vless", "network": "ws", "tls": True}}
        self.assertEqual(subscriptions.connection_details(legacy, "JSON"), ("VLESS", "WS", "TLS", "JSON"))
        self.assertEqual(subscriptions.connection_details({"proxy": {"type": "ss"}}), ("SS",))

    def test_maps_provider_profiles_to_existing_routes_and_keeps_shared_outbounds(self):
        nodes = database()['nodes']
        nodes += [
            {**nodes[0], 'proxy': {'name': 'stale-a'}, 'stale': True},
            {**nodes[0], 'proxy': {'name': 'another-subscription-a'}, 'subscription': 'another'},
        ]
        nodes[1].pop('source_key')
        groups = []
        subscriptions.parse_response(feed(), 'xray', profile_groups=groups)
        profiles = subscriptions._resolve_provider_profiles(groups, nodes, 'sid')
        self.assertEqual(profiles, [
            {'name': '🇸🇪 Север', 'protocol': 'VLESS', 'transport': 'TCP / XHTTP', 'security': 'TLS',
             'format': 'JSON', 'members': ['Subscription-a', 'Subscription-b']},
            {'name': '🇫🇮 Резерв', 'protocol': 'VLESS', 'transport': 'TCP', 'security': 'TLS',
             'format': 'JSON', 'members': ['Subscription-a']},
        ])

    def test_refresh_updates_profile_rows_without_reapplying_the_same_nodes(self):
        db = database()
        unchanged_feed = json.dumps(json.loads(feed())[:1])
        with (patch.object(subscriptions, 'fetch', return_value=(unchanged_feed, None)),
              patch.object(subscriptions, 'pinned_channels', return_value=set()),
              patch.object(subscriptions.manager, 'read', return_value=db),
              patch.object(subscriptions.manager, 'put') as put,
              patch.object(subscriptions.manager, 'save') as save,
              patch.object(subscriptions.manager, 'sync') as sync,
              patch.object(subscriptions.clients, 'binary', return_value=True),
              patch.object(subscriptions.clients, 'validate') as validate):
            subscriptions.refresh('sid')
        put.assert_called_once()
        saved = put.call_args.args[1]
        self.assertEqual(saved['nodes'], db['nodes'])
        profiles = saved['subscriptions']['sid']['provider_profiles']
        self.assertEqual([profile['name'] for profile in profiles], ['🇸🇪 Север'])
        self.assertEqual(profiles[0]['members'], ['Subscription-a', 'Subscription-b'])
        save.assert_not_called()
        sync.assert_not_called()
        validate.assert_not_called()

    def test_info_action_only_requests_profiles_when_explicitly_enabled(self):
        db = database()
        metadata = {'total': 100}
        with (patch.object(subscriptions, 'fetch', side_effect=[(feed(), metadata), ('', metadata)]) as fetch,
              patch.object(subscriptions.manager, 'read', return_value=db),
              patch.object(subscriptions.manager, 'put') as put,
              patch.object(subscriptions.manager, 'save') as save,
              patch.object(subscriptions.manager, 'sync') as sync):
            subscriptions.handle('subscription_info_refresh', {'subscription': ['sid'], 'profiles': ['1']})
            fetch.assert_called_once_with('https://example.com', 'happ', info_only=False)
            put.assert_called_once_with(subscriptions.manager.DB, db)
            sub = db['subscriptions']['sid']
            self.assertEqual(sub['usage'], metadata)
            self.assertEqual(len(sub['provider_profiles']), 2)
            subscriptions.refresh_usage('sid')
            self.assertEqual(fetch.call_args.kwargs, {'info_only': True})
            self.assertEqual(len(sub['provider_profiles']), 2)
            save.assert_not_called()
            sync.assert_not_called()
