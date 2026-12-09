"""Verify native Mihomo lowering of Happ subscription routing metadata."""

from pathlib import Path
import sys
import unittest


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

from vpn_happ_routing import compile_happ_profile, profile_snapshot
from vpn_profile_runtime import _pool, profile_rules


PROXY = {"name": "Subscriber server", "type": "vless", "server": "proxy.example", "port": 443}


class HappRoutingTests(unittest.TestCase):
    def test_explicit_route_order_and_ip_if_nonmatch_put_fallback_after_both_passes(self):
        model = compile_happ_profile({
            "RouteOrder": "block-proxy-direct", "GlobalProxy": "false", "DomainStrategy": "IPIfNonMatch",
            "BlockSites": ["full:blocked.example"], "BlockIp": ["8.8.8.8"],
            "ProxySites": ["domain:proxied.example"], "DirectSites": ["domain:direct.example"],
            "DirectIp": ["2001:db8::/32", "9.9.9.0/24"],
        }, PROXY)

        first = ["DOMAIN,blocked.example,REJECT", "IP-CIDR,8.8.8.8/32,REJECT,no-resolve",
                 "DOMAIN-SUFFIX,proxied.example,PROFILE-POOL", "DOMAIN-SUFFIX,direct.example,DIRECT",
                 "IP-CIDR,9.9.9.0/24,DIRECT,no-resolve"]
        second = [line.removesuffix(",no-resolve") for line in first if line.startswith("IP-CIDR,")]
        self.assertEqual(profile_rules(model), [*first, *second, "MATCH,DIRECT"])
        self.assertEqual(model["policy"]["candidate_tags"], ["proxy"])
        self.assertEqual(model["policy"]["observe_tags"], [])
        self.assertEqual(_pool(model, ())["proxies"][0]["server"], PROXY["server"])
        self.assertEqual(PROXY["name"], "Subscriber server")

    def test_dns_uses_public_bootstrap_scoped_routes_and_ipv4_hosts(self):
        model = compile_happ_profile({
            "DomainStrategy": "AsIs", "GlobalProxy": True, "RouteOrder": "PROXY_DIRECT_BLOCK",
            "ProxySites": ["domain:example.net"], "DirectSites": ["full:sub.example.net", "full:direct.test"],
            "BlockSites": ["full:blocked.test"], "RemoteDNSType": "DoU", "RemoteDNSIP": "9.9.9.9",
            "DomesticDNSType": "DoH", "DomesticDNSDomain": "https://resolver.example/dns-query",
            "DomesticDNSIP": "8.8.4.4", "DnsHosts": {"local.test": ["192.0.2.1", "2001:db8::1"]},
        }, PROXY)

        dns = model["dns"]
        self.assertFalse(dns["ipv6"])
        self.assertEqual(dns["nameserver"], ["9.9.9.9#PROFILE-POOL"])
        self.assertEqual(dns["default-nameserver"], ["8.8.4.4"])
        self.assertEqual(dns["proxy-server-nameserver"], ["https://resolver.example/dns-query"])
        self.assertEqual(dns["nameserver-policy"], {"+.example.net": ["9.9.9.9#PROFILE-POOL"],
                                                    "direct.test": ["https://resolver.example/dns-query"],
                                                    "blocked.test": ["rcode://name_error"]})
        self.assertEqual(model["hosts"], {"resolver.example": "8.8.4.4", "local.test": ["192.0.2.1"]})
        self.assertEqual(profile_rules(model)[-1], "MATCH,PROFILE-POOL")

    def test_geosite_retains_asset_identity_and_scoped_dns_policy(self):
        profile = {"DirectSites": ["geosite:example"], "Geositeurl": "https://assets.example/geosite.dat",
                   "LastUpdated": 1796760750, "UseChunkFiles": "true"}
        model = compile_happ_profile(profile, PROXY)
        self.assertEqual(model["geo_sources"], {"GeoSite.dat": {"url": profile["Geositeurl"],
                                                                  "revision": "1796760750"}})
        self.assertEqual(model["rules"], ["GEOSITE,example,DIRECT"])
        self.assertIn("geosite:example", model["dns"]["nameserver-policy"])
        self.assertEqual(profile_snapshot(profile)["assets"], ["GeoSite.dat"])

    def test_geoip_uses_the_happ_source_and_preserves_no_resolve(self):
        profile = {"DirectIp": ["geoip:private", "geoip:ru"], "DomainStrategy": "AsIs"}
        model = compile_happ_profile(profile, PROXY)
        self.assertEqual(model["geo_sources"], {"GeoIP.dat": {
            "url": "https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/geoip.dat", "revision": "",
        }})
        self.assertEqual(model["rules"], ["GEOIP,private,DIRECT,no-resolve", "GEOIP,ru,DIRECT,no-resolve"])
        custom = compile_happ_profile({**profile, "Geoipurl": "https://geo.example/db.dat", "LastUpdated": "42"}, PROXY)
        self.assertEqual(custom["geo_sources"], {"GeoIP.dat": {"url": "https://geo.example/db.dat", "revision": "42"}})

    def test_unsupported_policy_is_explicit_and_still_inspectable(self):
        for profile in ({"FakeDNS": True}, {"RouteOrder": "proxy-proxy-direct"}, {"DirectPorts": ["443"]},
                        {"DirectIp": ["geoip:ru"], "Geoipurl": "http://assets.example/geoip.dat"},
                        {"DirectSites": ["geosite:example"], "Geositeurl": "http://example.test/geosite.dat"},
                        {"RemoteDNSType": "DoU", "RemoteDNSIP": "10.0.0.1"}):
            with self.subTest(profile=profile), self.assertRaises(ValueError):
                compile_happ_profile(profile, PROXY)
        self.assertEqual(profile_snapshot({"FakeDNS": True, "BlockIp": ["geoip:ads"]})["assets"], ["GeoIP.dat"])
