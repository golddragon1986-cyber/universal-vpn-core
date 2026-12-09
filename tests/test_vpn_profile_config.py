import sys
import unittest
from pathlib import Path


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

from vpn_profile_config import POOL, compile_profile


def vless(tag, host, port):
    return {
        'tag': tag, 'protocol': 'vless',
        'settings': {'vnext': [{'address': host, 'port': port,
                               'users': [{'id': '12345678-1234-1234-1234-123456789abc',
                                          'encryption': 'none'}]}]},
        'streamSettings': {'network': 'raw', 'security': 'reality', 'realitySettings': {
            'serverName': 'www.example.org', 'fingerprint': 'chrome', 'publicKey': 'example-public-key',
            'shortId': 'abcd',
        }},
    }


def profile():
    return {
        'remarks': 'Provider profile',
        'inbounds': [
            {'tag': 'socks-in', 'protocol': 'socks', 'listen': '127.0.0.1', 'port': 10808,
             'sniffing': {'enabled': True, 'destOverride': ['http', 'tls'], 'routeOnly': True,
                          'domainsExcluded': ['excluded.example']}},
            {'tag': 'http-in', 'protocol': 'http', 'listen': '127.0.0.1', 'port': 10809},
        ],
        'outbounds': [
            vless('vpn-extra', 'extra.example', 443),
            vless('vpn-auto-1', 'first.example', 443),
            vless('vpn-auto-2', 'second.example', 8443),
            {'tag': 'direct', 'protocol': 'freedom'},
            {'tag': 'block', 'protocol': 'blackhole', 'settings': {'response': {'type': 'none'}}},
        ],
        'routing': {
            'domainStrategy': 'IPIfNonMatch',
            'balancers': [{'tag': 'auto', 'selector': ['vpn-auto-'], 'fallbackTag': 'direct',
                           'strategy': {'type': 'leastLoad', 'settings': {'expected': 2}}}],
            'rules': [
                {'type': 'field', 'inboundTag': ['http-in'], 'outboundTag': 'block'},
                {'type': 'field', 'domain': ['full:lan.example', 'domain:home.example'], 'network': 'tcp',
                 'outboundTag': 'direct'},
                {'type': 'field', 'ip': ['geoip:private', '192.0.2.0/24'], 'outboundTag': 'direct'},
                {'type': 'field', 'domain': ['domain:ads.example'], 'outboundTag': 'block'},
                {'type': 'field', 'domain': ['full:extra.example'], 'outboundTag': 'vpn-extra'},
                {'type': 'field', 'inboundTag': ['socks-in'], 'balancerTag': 'auto'},
            ],
        },
        'burstObservatory': {
            'subjectSelector': ['vpn-'],
            'pingConfig': {'destination': 'https://probe.example/generate_204', 'interval': '1m', 'sampling': 3},
        },
        'dns': {
            'queryStrategy': 'UseIPv4',
            'servers': [
                'https+local://dns.example/dns-query',
                {'address': '192.0.2.53', 'port': 5353, 'domains': ['domain:home.example', 'full:lan.example'],
                 'skipFallback': True},
                'localhost',
            ],
            'hosts': {'full:lan.example': '192.0.2.20', 'domain:local.example': ['192.0.2.21', '192.0.2.22']},
        },
    }


class VpnProfileConfigTests(unittest.TestCase):
    def test_single_xray_endpoint_keeps_dns_and_routes(self):
        source = profile()
        source["outbounds"] = source["outbounds"][:1] + source["outbounds"][-2:]
        source["routing"] = {"rules": [
            {"domain": ["domain:local.example"], "outboundTag": "direct"},
            {"network": "udp", "port": "443", "outboundTag": "block"},
        ]}
        compiled = compile_profile(source)
        self.assertEqual(compiled["rules"], [
            "DOMAIN-SUFFIX,local.example,DIRECT", "AND,((DST-PORT,443),(NETWORK,udp)),REJECT",
        ])
        self.assertEqual(compiled["policy"]["observe_tags"], [])
        self.assertEqual(compiled["policy"]["fallback_tag"], "vpn-extra")
        self.assertIn("nameserver-policy", compiled["dns"])

    def test_scoped_profile_rules_use_original_match_order_and_tag_prefixes(self):
        model = compile_profile(profile())
        policy = model['policy']
        self.assertEqual(policy['candidate_tags'], ['vpn-auto-1', 'vpn-auto-2'])
        self.assertEqual(policy['observe_tags'], ['vpn-extra', 'vpn-auto-1', 'vpn-auto-2'])
        self.assertEqual(model['fallback_target'], 'DIRECT')
        self.assertEqual(model['default_target'], 'PROFILE-OUT-1')
        self.assertEqual(model['rules'], [
            'AND,((OR,((DOMAIN,lan.example),(DOMAIN-SUFFIX,home.example))),(NETWORK,tcp)),DIRECT',
            'OR,((GEOIP,private,no-resolve),(IP-CIDR,192.0.2.0/24,no-resolve)),DIRECT',
            'DOMAIN-SUFFIX,ads.example,REJECT',
            'DOMAIN,extra.example,PROFILE-OUT-1',
            f'MATCH,{POOL}',
        ])
        self.assertEqual(model['proxies']['vpn-auto-2']['port'], 8443)
        self.assertEqual(model['proxies']['vpn-auto-2']['network'], 'tcp')
        self.assertEqual(model['proxies']['vpn-auto-2']['reality-opts']['short-id'], 'abcd')

    def test_compiles_private_dns_and_route_only_sniffing(self):
        model = compile_profile(profile())
        self.assertEqual(model['dns'], {
            'enable': True, 'ipv6': False,
            'nameserver': ['https://dns.example/dns-query#DIRECT', 'system#DIRECT'],
            'nameserver-policy': {'+.home.example': ['192.0.2.53:5353#INHERIT'],
                                  'lan.example': ['192.0.2.53:5353#INHERIT']},
        })
        self.assertEqual(model['hosts'], {'lan.example': '192.0.2.20',
                                          '+.local.example': ['192.0.2.21', '192.0.2.22']})
        self.assertEqual(model['sniffer'], {'enable': True, 'parse-pure-ip': True, 'override-destination': False,
                                            'sniff': {'HTTP': {}, 'TLS': {}}, 'skip-domain': ['excluded.example']})

    def test_planvpn_geo_rules_udp_block_and_bittorrent_limit(self):
        source = profile()
        source['routing']['domainMatcher'] = 'hybrid'
        source['routing']['rules'] = [
            {'type': 'field', 'inboundTag': ['dns-internal'], 'outboundTag': 'direct'},
            {'type': 'field', 'network': 'udp', 'port': '443', 'outboundTag': 'block'},
            {'type': 'field', 'protocol': ['bittorrent'], 'outboundTag': 'direct'},
            {'type': 'field', 'domain': ['geosite:youtube', 'geosite:github'], 'balancerTag': 'auto'},
            {'type': 'field', 'ip': ['geoip:ru'], 'outboundTag': 'direct'},
            {'type': 'field', 'network': 'tcp,udp', 'balancerTag': 'auto'},
        ]
        source['dns']['tag'] = 'dns-internal'
        source['dns']['servers'][1]['domains'].append('geosite:category-ru')
        model = compile_profile(source)
        self.assertEqual(model['rules'], [
            'AND,((DST-PORT,443),(NETWORK,udp)),REJECT',
            f'OR,((GEOSITE,youtube),(GEOSITE,github)),{POOL}',
            'GEOIP,ru,DIRECT,no-resolve', f'MATCH,{POOL}',
        ])
        self.assertEqual(model['dns']['nameserver-policy']['geosite:category-ru'], ['192.0.2.53:5353#DIRECT'])
        self.assertEqual(model['omitted_rules'], ['bittorrent'])
        self.assertEqual(model['bittorrent_positions'], [1])

    def test_dns_tag_keeps_its_explicit_outbound_and_local_override(self):
        source = profile()
        source["dns"] = {"tag": "dns-internal", "servers": ["1.1.1.1", "https+local://dns.example/dns-query"]}
        source["routing"]["rules"].insert(0, {"inboundTag": ["dns-internal"], "outboundTag": "vpn-extra"})
        self.assertEqual(compile_profile(source)["dns"]["nameserver"],
                         ["1.1.1.1#PROFILE-OUT-1", "https://dns.example/dns-query#DIRECT"])
        source["routing"]["rules"][0] = {"inboundTag": ["dns-internal"], "balancerTag": "auto"}
        self.assertEqual(compile_profile(source)["dns"]["nameserver"],
                         ["1.1.1.1#PROFILE-POOL", "https://dns.example/dns-query#DIRECT"])

    def test_bittorrent_in_another_inbound_or_after_catchall_is_out_of_scope(self):
        source = profile()
        rule = {'type': 'field', 'protocol': ['bittorrent'], 'outboundTag': 'direct'}
        source['routing']['rules'].insert(0, {**rule, 'inboundTag': ['http-in']})
        source['routing']['rules'].append(rule)
        model = compile_profile(source)
        self.assertEqual(model['omitted_rules'], [])
        self.assertNotIn('bittorrent_positions', model)

    def test_routing_scope_excludes_conditions_only_used_by_unbound_inbound(self):
        source = profile()
        expected = compile_profile(source)['rules']
        source['routing']['rules'][0]['protocol'] = ['http']
        self.assertEqual(compile_profile(source)['rules'], expected)
        source['routing']['rules'][0]['inboundTag'] = ['socks-in']
        with self.assertRaises(ValueError):
            compile_profile(source)

    def test_inbound_scope_does_not_match_a_substring_of_a_malformed_tag(self):
        source = profile()
        source['routing']['rules'][0]['inboundTag'] = 'another-socks-in'
        with self.assertRaises(ValueError):
            compile_profile(source)

    def test_ip_if_non_match_adds_resolving_pass_only_without_a_catchall(self):
        source = profile()
        source['routing']['rules'] = [
            {'type': 'field', 'ip': ['192.0.2.0/24'], 'outboundTag': 'block'},
            {'type': 'field', 'domain': ['domain:lan.example'], 'outboundTag': 'direct'},
        ]
        rules = compile_profile(source)['rules']
        self.assertEqual(rules[:2], ['IP-CIDR,192.0.2.0/24,REJECT,no-resolve', 'DOMAIN-SUFFIX,lan.example,DIRECT'])
        self.assertIn('IP-CIDR,192.0.2.0/24,REJECT', rules[2:])

    def test_ordinary_profiles_keep_their_existing_import_path(self):
        source = profile()
        source['routing']['balancers'][0]['strategy']['type'] = 'random'
        self.assertIsNone(compile_profile(source))
