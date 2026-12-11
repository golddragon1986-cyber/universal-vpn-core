import base64
import json
import sys
import unittest
from copy import deepcopy
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import Mock, patch
from urllib.parse import urlsplit


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import vpn_subscriptions as subscriptions
import vpn_profile_runtime as runtime
from vpn_profile_inspection import inspect_subscription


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
    return {'subscriptions': {'sid': {'name': 'Subscription', 'url': 'https://example.com',
                                       'profile': 'happ', 'engine': 'xray'}},
            'nodes': nodes}


class SubscriptionProfilesTests(unittest.TestCase):
    def mixed_feed(self):
        servers = [outbound(host + ".example", tag="node-" + host) for host in ("sv", "fl", "fr")]
        servers[2]["settings"]["vnext"][0]["users"][0]["encryption"] = "mlkem768x25519plus.native.0rtt.example"
        pool = {
            "outbounds": servers,
            "observatory": {"subjectSelector": ["node-"], "enableConcurrency": True},
            "routing": {"balancers": [{"tag": "auto", "selector": ["node-"], "strategy": {"type": "leastLoad"}}],
                        "rules": [{"type": "field", "network": "tcp,udp", "balancerTag": "auto"}]},
        }
        return [{**pool, "remarks": name} for name in ("Blocked", "Except RU", "All")] + [
            {"remarks": name, "outbounds": [node]} for name, node in zip(("SV", "FL", "FR"), servers)]

    def refresh_mixed(self, db, entries, validate=None, *, headers=None):
        body = json.dumps(entries).encode()
        with (patch.object(subscriptions, "subscription_target", side_effect=lambda url: (urlsplit(url), 443, [])),
              patch.object(subscriptions, "fetch_subscription_response",
                           return_value=(200, None, body, None, headers or {})),
              patch.object(subscriptions, "pinned_channels", return_value=set()),
              patch.object(subscriptions.manager, "read", side_effect=lambda: deepcopy(db)),
              patch.object(subscriptions.manager, "save", side_effect=db.update),
              patch.object(subscriptions.manager, "put", side_effect=lambda _, data: db.update(data)),
              patch.object(subscriptions.manager, "sync"),
              patch.object(subscriptions.clients, "binary", return_value=True),
              patch.object(subscriptions.clients, "validate", side_effect=validate),
              patch.object(runtime, "apply_profile_updates")):
            return subscriptions.refresh("sid")

    def test_explicit_servers_keep_names_and_encryption_when_shared_by_three_scenarios(self):
        db = database()
        db["subscriptions"]["sid"]["engine"] = "mihomo"
        entries = self.mixed_feed()
        # Simulate previous partial imports with several generations of the same endpoint.
        db["nodes"] = []
        for generation in range(3):
            for label in ("sv", "fl"):
                node = subscriptions.xray_vless(outbound(label + ".example"), label + str(generation), "mihomo")
                node["servername"] = str(generation) + ".example"
                db["nodes"].append({"subscription": "sid", "source_label": "Blocked", "balance": False,
                                    "proxy": node, "connection": node, "source_key": subscriptions.identity(node)})
        message = self.refresh_mixed(db, entries)
        self.assertIn("Сценариев: 3. Отдельных серверов: 3.", message)
        self.assertNotIn("Дублей", message)
        first_names = {n["source_label"]: n["proxy"]["name"] for n in db["nodes"]}
        for order in (entries, entries[3:] + entries[:3]):
            for server in entries[0]["outbounds"]:
                server["streamSettings"]["tlsSettings"] = {"serverName": order[0]["remarks"] + ".example"}
            self.refresh_mixed(db, order)
            self.assertEqual(len(db["nodes"]), 6)
            self.assertEqual(first_names, {n["source_label"]: n["proxy"]["name"] for n in db["nodes"]})
            profiles = db["subscriptions"]["sid"]["provider_profiles"]
            self.assertEqual([p["name"] for p in profiles], [e["remarks"] for e in order])
            self.assertEqual([p["name"] for p in profiles if p.get("standalone")], ["SV", "FL", "FR"])
            physical = {n["source_label"]: n["proxy"] for n in db["nodes"] if not n.get("provider_profile")}
            self.assertEqual(set(physical), {"SV", "FL", "FR"})
            self.assertNotIn("encryption", physical["SV"])
            self.assertEqual(physical["FR"]["encryption"], "mlkem768x25519plus.native.0rtt.example")
            for profile in profiles:
                if profile.get("standalone"):
                    self.assertNotIn("route", profile)
                    self.assertEqual(profile["members"], [first_names[profile["name"]]])
                else:
                    self.assertEqual(profile["route"], first_names[profile["name"]])
                    self.assertEqual(profile["members"], [first_names[k] for k in ("SV", "FL", "FR")])
            for n in db["nodes"]:
                if model := n.get("provider_profile"):
                    self.assertEqual(model["proxies"]["node-fr"]["encryption"], physical["FR"]["encryption"])

    def test_happ_json_refresh_uses_geodat_from_routing_header(self):
        db = database()
        db["subscriptions"]["sid"]["engine"] = "mihomo"
        db["nodes"] = []
        entries = self.mixed_feed()
        for profile in entries[:2]:
            profile["outbounds"] = [*profile["outbounds"], {"tag": "direct", "protocol": "freedom"}]
        entries[0]["routing"] = {**entries[0]["routing"], "rules": [
            {"type": "field", "domain": ["geosite:provider-blocked"], "balancerTag": "auto"},
            *entries[0]["routing"]["rules"],
        ]}
        entries[1]["routing"] = {**entries[1]["routing"], "rules": [
            {"type": "field", "ip": ["geoip:provider-country"], "outboundTag": "direct"},
            *entries[1]["routing"]["rules"],
        ]}
        # Simulate the installed database from before support for header assets.
        self.refresh_mixed(db, entries)
        previous = {node["source_label"]: node["proxy"]["name"] for node in db["nodes"]}

        header = {"Geositeurl": "https://geo.example.test/custom-site.dat",
                  "Geoipurl": "https://geo.example.test/custom-ip.dat", "LastUpdated": 1796760750,
                  "DirectSites": ["geosite:header-policy"]}
        encoded = base64.b64encode(json.dumps(header).encode()).decode("ascii")
        message = self.refresh_mixed(db, entries, headers={"Routing": "happ://routing/onadd/" + encoded,
                                                           "Routing-Enable": "true"})
        self.assertIn("Сценариев: 3. Отдельных серверов: 3.", message)
        self.assertEqual({node["source_label"]: node["proxy"]["name"] for node in db["nodes"]}, previous)
        models = {node["source_label"]: node["provider_profile"] for node in db["nodes"]
                  if node.get("provider_profile")}
        self.assertEqual(models["Blocked"]["geo_sources"], {
            "GeoSite.dat": {"url": header["Geositeurl"], "revision": str(header["LastUpdated"])},
        })
        self.assertEqual(models["Except RU"]["geo_sources"], {
            "GeoIP.dat": {"url": header["Geoipurl"], "revision": str(header["LastUpdated"])},
        })
        self.assertNotIn("geo_sources", models["All"])
        self.assertIn("GEOSITE,provider-blocked,PROFILE-POOL", models["Blocked"]["rules"])
        self.assertIn("GEOIP,provider-country,DIRECT,no-resolve", models["Except RU"]["rules"])
        for model in models.values():
            self.assertNotIn("header-policy", json.dumps(model["rules"]))

    def test_partial_json_only_updates_complete_and_accepted_groups(self):
        db = database()
        db["subscriptions"]["sid"]["engine"] = "mihomo"
        entries = self.mixed_feed()
        self.refresh_mixed(db, entries)
        saved = deepcopy(db["subscriptions"]["sid"]["provider_profiles"][0])
        broken = deepcopy(entries[0])
        broken["outbounds"][0]["settings"]["vnext"][0]["users"][0]["encryption"] = "unsupported"
        other = deepcopy(entries[1])
        other["remarks"] = "Other"
        bad_core = deepcopy(entries[2])
        bad_core["remarks"] = "Rejected"
        bad_core["outbounds"][0]["settings"]["vnext"][0]["address"] = "rejected.example"

        def validate(engine, cfg):
            if any(proxy["server"] == "rejected.example" for proxy in cfg["proxies"]):
                raise ValueError("Invalid endpoint")

        self.refresh_mixed(db, [broken, other, bad_core, *entries[3:]], validate)
        profiles = db["subscriptions"]["sid"]["provider_profiles"]
        self.assertIn(saved, profiles)
        self.assertEqual(len(profiles), 7)
        self.assertEqual({p["name"] for p in profiles if p.get("route")}, {"Blocked", "Except RU", "All", "Other"})
        self.assertFalse(any(n["proxy"]["server"] == "rejected.example" for n in db["nodes"]))

    def test_create_subscription_opens_a_dedicated_dialog(self):
        with patch.object(subscriptions.clients, "binary", side_effect=lambda key: key != "xray"):
            html = subscriptions.add_subscription_controls()
        self.assertIn('data-vpn-sub-add aria-haspopup="dialog" aria-controls="vpn-add-sub"', html)
        self.assertNotIn("<details", html)
        dialog = html.split('<dialog class="vpn-auto-dialog" id="vpn-add-sub"', 1)[1].split("</dialog>", 1)[0]
        self.assertIn('method="post" action="/action"', dialog)
        self.assertIn('name="action" value="subscription_add"', dialog)
        for field in ("name", "url", "client", "profile"):
            self.assertEqual(dialog.count(f'name="{field}"'), 1)
        self.assertIn('value="mihomo" selected', dialog)
        self.assertIn('value="sing-box"', dialog)
        self.assertNotIn('value="xray"', dialog)
        self.assertIn('type="button" data-vpn-auto-close', dialog)

    def test_provider_and_scenarios_share_style_but_only_scenarios_load_on_demand(self):
        sub = database()["subscriptions"]["sid"]
        self.assertEqual(subscriptions.edit_dialog("sid", sub).count('class="vpn-subscription-inspection"'), 1)
        sub["happ_metadata"] = {"profile-title": "A <provider>"}
        dialog = subscriptions.edit_dialog("sid", sub)
        self.assertEqual(dialog.count('class="vpn-subscription-inspection"'), 2)
        self.assertEqual(dialog.count('data-vpn-inspection="sid"'), 1)
        self.assertLess(dialog.index("A &lt;provider&gt;"), dialog.index('data-vpn-inspection="sid"'))


    def test_open_happ_profile_is_bound_to_the_imported_endpoint(self):
        from vpn_happ_routing import compile_happ_profile

        nodes_and_policy = {
            "routing": {"action": "onadd", "profile": {"GlobalProxy": "true", "DirectSites": ["domain:local.example"]}}
        }
        source = "socks5://proxy.example:1080#Office"
        groups = []
        imported = subscriptions.parse_response(source, "mihomo", profile_groups=groups, happ_metadata=nodes_and_policy)
        group, = groups
        physical = {"subscription": "sid", "proxy": {**imported[0], "name": "Office-proxy"},
                    "source_key": subscriptions.identity(imported[0])}
        model = compile_happ_profile(group["happ_routing"], group["happ_proxy"])
        nodes = [physical]
        sub = {"name": "Sample"}
        subscriptions._update_provider_routes([(group, model)], "sid", sub, nodes, {"Office-proxy"},
                                              lambda name, _: {"name": name, "port": 18600})
        subscriptions._update_provider_profiles(sub, groups, nodes, "sid")
        route, = sub["provider_profiles"]
        self.assertEqual(route["members"], ["Office-proxy"])
        self.assertFalse(nodes[1]["balance"])
        self.assertEqual(model["rules"], ["DOMAIN-SUFFIX,local.example,DIRECT"])

    def test_inspection_keeps_source_order_and_reports_used_and_missing_geodat(self):
        source = json.loads(feed())
        source[0]['routing'] = {'rules': [
            {'type': 'field', 'ip': ['geoip:private'], 'outboundTag': 'direct'},
            {'type': 'field', 'domain': ['geosite:youtube'], 'balancerTag': 'auto',
             'unsupported': {'credentials': 'do not keep this'}},
        ]}
        groups = []
        subscriptions.parse_response(json.dumps(source), 'xray', profile_groups=groups)
        db = database()
        db['nodes'].append({
            'subscription': 'sid',
            'proxy': {'name': 'operational-route'},
            'provider_profile_key': groups[0]['key'],
            'provider_profile': {'rules': ['GEOIP,private,DIRECT,no-resolve'],
                                 'default_target': 'PROFILE-POOL'},
        })
        sub = db['subscriptions']['sid']
        subscriptions._update_provider_profiles(sub, groups, db['nodes'], 'sid')
        with TemporaryDirectory() as directory:
            location = Path(directory) / 'profile-runtime'
            (location.parent / 'GeoIP.dat').write_bytes(b'test cached data')
            with patch.object(runtime, 'ROOT', location), patch.object(runtime, '_download_geo') as download:
                details = inspect_subscription(sub, db['nodes'])
                self.assertFalse(location.exists())
                download.assert_not_called()
        self.assertEqual(len(details), 1)
        profile = details[0]
        self.assertEqual(profile['state'], 'applied')
        self.assertEqual(profile['provider_rules'], [
            {'ip': ['geoip:private'], 'outboundTag': ['direct']},
            {'domain': ['geosite:youtube'], 'balancerTag': ['auto'], 'other_fields': ['unsupported']},
        ])
        self.assertEqual(profile['effective_rules'], ['GEOIP,private,DIRECT,no-resolve', 'MATCH,PROFILE-POOL'])
        self.assertEqual([(a['name'], a['size'], a['used']) for a in profile['assets']],
                         [('GeoIP.dat', 16, True), ('GeoSite.dat', None, False)])

    def test_inspection_reports_bittorrent_from_the_running_generation(self):
        profile = {'rules': ['MATCH,PROFILE-POOL'], 'bittorrent_positions': [0],
                   'omitted_rules': ['bittorrent']}
        node = {'proxy': {'name': 'route'}, 'provider_profile': profile}
        subscription = {'provider_profiles': [{'name': 'Plan VPN', 'route': 'route'}]}
        instance = SimpleNamespace(model=profile, bittorrent=False,
                                   process=Mock(poll=Mock(return_value=None)))
        with patch.dict(runtime._INSTANCES, {'route': instance}), \
                patch.object(runtime, '_use_bittorrent', return_value=True) as capability:
            stock = inspect_subscription(subscription, [node])[0]
            self.assertEqual(stock['effective_rules'], ['MATCH,PROFILE-POOL'])
            self.assertEqual(stock['omitted_rules'], ['bittorrent'])
            instance.bittorrent = True
            native = inspect_subscription(subscription, [node])[0]
            self.assertEqual(native['effective_rules'], ['PROTOCOL,bittorrent,DIRECT', 'MATCH,PROFILE-POOL'])
            self.assertEqual(native['omitted_rules'], [])
            capability.assert_not_called()

    def test_connection_details_describe_the_canonical_connection_instead_of_local_bridge(self):
        source = subscriptions.xray_vless(outbound("a.example", security="reality"), "Sweden", "xray")
        node = {"proxy": {"name": "sub-Sweden", "type": "socks5"}, "connection": source}
        self.assertEqual(subscriptions.connection_details(node), ("VLESS", "TCP", "REALITY"))
        legacy = {"proxy": {"type": "vless", "network": "ws", "tls": True}}
        self.assertEqual(subscriptions.connection_details(legacy), ("VLESS", "WS", "TLS"))
        upgrade = {"proxy": {**legacy["proxy"], "ws-opts": {"v2ray-http-upgrade": True}}}
        self.assertEqual(subscriptions.connection_details(upgrade), ("VLESS", "HTTPUpgrade", "TLS"))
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

    def test_operational_profile_lists_only_its_selected_underlying_members(self):
        profiles = json.loads(feed())
        profiles[0]['outbounds'][1]['tag'] = 'another-proxy'
        groups = []
        subscriptions.parse_response(json.dumps(profiles), 'xray', profile_groups=groups)
        nodes = database()['nodes']
        nodes.append({'proxy': {'name': 'operational-route'}, 'subscription': 'sid',
                      'provider_profile_key': groups[0]['key'], 'provider_profile_tags': ['another-proxy'],
                      'provider_profile': {'test': 'not part of the display snapshot'}})
        result = subscriptions._resolve_provider_profiles(groups, nodes, 'sid')
        self.assertEqual(result[0], {
            'name': '🇸🇪 Север', 'protocol': 'VLESS', 'transport': 'TCP / XHTTP', 'security': 'TLS',
            'format': 'JSON', 'members': ['Subscription-b'], 'route': 'operational-route',
        })
        self.assertNotIn('route', result[1])

    def test_operational_profile_preserves_its_route_and_balance_state_on_refresh(self):
        profiles = json.loads(feed())
        model = {'policy': {'candidate_tags': ['proxy'], 'fallback_tag': 'reserve'}}
        nodes = database()['nodes']
        used = {node['proxy']['name'] for node in nodes}
        subscription = {'name': 'Subscription'}

        def update():
            groups = []
            subscriptions.parse_response(json.dumps(profiles), 'xray', profile_groups=groups)
            return subscriptions._update_provider_routes([(groups[0], model)], 'sid', subscription, nodes, used,
                                                         lambda name, *_: {'name': name, 'type': 'socks5'})

        self.assertEqual(update(), {nodes[-1]['proxy']['name']})
        node = nodes[-1]
        self.assertFalse(node['balance'])
        self.assertEqual(node['client'], 'mihomo')
        self.assertEqual(node['provider_profile_tags'], ['proxy', 'reserve'])
        name = node['proxy']['name']
        node.update(balance=True, stale=True)
        profiles[0]['remarks'] += '-50GB-30D'
        self.assertEqual(update(), {name})
        self.assertEqual(len(nodes), 3)
        self.assertTrue(node['balance'])
        self.assertNotIn('stale', node)

    def test_refresh_updates_profile_rows_without_reapplying_the_same_nodes(self):
        db = database()
        unchanged_feed = json.dumps(json.loads(feed())[:1])
        with (patch.object(subscriptions, 'fetch', return_value=(unchanged_feed, None, {})),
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

    def test_refresh_persists_operational_profile_without_replacing_physical_routes(self):
        db = database()
        physical = db['nodes'][:]
        profiles = json.loads(feed())[:1]
        profiles[0]['routing'] = {'balancers': [{'tag': 'main'}]}
        model = {'policy': {'candidate_tags': ['proxy'], 'fallback_tag': ''}}

        def profile_proxy(name, *_):
            return {'name': name, 'type': 'socks5', 'server': '127.0.0.1', 'port': 18600}

        def fetch(*_):
            return json.dumps(profiles), None, {}

        compiler = Mock(return_value=model)
        runtime_stub = SimpleNamespace(profile_proxy=profile_proxy, apply_profile_updates=Mock(),
                                       profile_omitted_rules=runtime.profile_omitted_rules)
        pinned = set()
        with (patch.dict(sys.modules, {'vpn_profile_config': SimpleNamespace(compile_profile=compiler),
                                      'vpn_profile_runtime': runtime_stub}),
              patch.object(subscriptions, 'fetch', side_effect=fetch),
              patch.object(subscriptions, 'pinned_channels', return_value=pinned),
              patch.object(subscriptions.manager, 'read', side_effect=lambda: deepcopy(db)),
              patch.object(subscriptions.manager, 'save', side_effect=db.update) as save,
              patch.object(subscriptions.manager, 'put'),
              patch.object(subscriptions.manager, 'sync') as sync,
              patch.object(subscriptions.clients, 'binary', return_value=True),
              patch.object(subscriptions.clients, 'validate')):
            subscriptions.refresh('sid')
            name = db['nodes'][-1]['proxy']['name']
            self.assertEqual(db['nodes'][:-1], physical)
            self.assertEqual(db['nodes'][-1]['provider_profile'], model)
            shown = db['subscriptions']['sid']['provider_profiles'][0]
            self.assertEqual((shown['route'], shown['members']), (name, ['Subscription-a', 'Subscription-b']))
            subscriptions.refresh('sid')
            compiler.side_effect = ValueError('sensitive provider details')
            message = subscriptions.refresh('sid')
            self.assertIn('Не удалось перенести маршрутизацию профилей в Mihomo: 1', message)
            self.assertNotIn('sensitive provider details', message)
            self.assertFalse(db['nodes'][-1].get('stale'))
            self.assertEqual(db['nodes'][-1]['provider_profile'], model)
            save.assert_called_once()
            sync.assert_called_once()
            runtime_stub.apply_profile_updates.assert_called_once_with(save.call_args.args[0], [db['nodes'][-1]])
            pinned.add(name)
            profiles[0].pop('routing')
            subscriptions.refresh('sid')
            self.assertEqual(db['nodes'][-1]['proxy']['name'], name)
            self.assertTrue(db['nodes'][-1]['stale'])
            self.assertNotIn('route', db['subscriptions']['sid']['provider_profiles'][0])

    def test_info_action_only_requests_profiles_when_explicitly_enabled(self):
        db = database()
        metadata = {'total': 100}
        with (patch.object(subscriptions, 'fetch', side_effect=[(feed(), metadata, {}), ('', metadata, {})]) as fetch,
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
