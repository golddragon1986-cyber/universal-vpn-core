"""Exercise the subscription GeoIP converter with real protobuf records."""

import ipaddress
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))
import vpn_happ_geoip as geoip
import vpn_profile_runtime as runtime


def varint(number):
    result = bytearray()
    while number > 127:
        result.append((number & 127) | 128)
        number >>= 7
    result.append(number)
    return bytes(result)


def message(field, payload):
    return varint(field << 3 | 2) + varint(len(payload)) + payload


def category(name, *networks, reverse=False):
    payload = message(1, name.encode())
    for value in networks:
        net = ipaddress.ip_network(value)
        cidr = message(1, net.network_address.packed) + b"\x10" + varint(net.prefixlen)
        payload += message(2, cidr)
    if reverse:
        payload += b"\x18\x01"
    return message(1, payload)


class HappGeoIPTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(TemporaryDirectory()))
        self.source = self.root / "GeoIP.dat"
        self.exports = self.root / "exports"
        self.compiled = []

        def fake_convert(command, **_):
            self.assertEqual(command[:4], ["mihomo", "convert-ruleset", "ipcidr", "text"])
            self.compiled.append(Path(command[4]).read_text("ascii").splitlines())
            Path(command[5]).write_bytes(b"valid-fixture")

        self.enterContext(patch.object(geoip.subprocess, "run", side_effect=fake_convert))

    def compile(self, *rules, include_ipv6=False):
        return geoip.compile_geoip(rules, source=self.source, directory=self.exports, binary="mihomo",
                                   include_ipv6=include_ipv6)

    def test_rewrites_nested_and_source_matches_without_ipv6_and_reuses_cache(self):
        self.source.write_bytes(category("PRIVATE", "10.0.0.0/8", "fc00::/7") +
                                category("RU", "203.0.113.0/24") + category("EXTRA", "198.51.100.0/24"))
        rules = (
            "GEOIP,Private,TRANSIT,no-resolve",
            "AND,((NETWORK,tcp),(OR,((GEOIP,ru),(NOT,((GEOIP,private,no-resolve)))))),POOL",
            "SRC-GEOIP,private,REJECT",
            "GEOSITE,ru,DIRECT",
            "MATCH,POOL",
        )
        rewritten, providers = self.compile(*rules)
        private = rewritten[0].split(",")[1]
        ru = next(name for name in providers if name != private)
        self.assertEqual(rewritten, [
            f"RULE-SET,{private},TRANSIT,no-resolve",
            f"AND,((NETWORK,tcp),(OR,((RULE-SET,{ru}),(NOT,((RULE-SET,{private},no-resolve)))))),POOL",
            f"RULE-SET,{private},REJECT,src",
            "GEOSITE,ru,DIRECT",
            "MATCH,POOL",
        ])
        self.assertEqual(self.compiled, [["10.0.0.0/8"], ["203.0.113.0/24"]])
        self.assertTrue(all(spec["format"] == "mrs" and spec["behavior"] == "ipcidr"
                            for spec in providers.values()))
        self.assertEqual(self.compile(*rules), (rewritten, providers))
        self.assertEqual(len(self.compiled), 2)

        self.source.write_bytes(category("PRIVATE", "172.16.0.0/12") + category("RU", "192.0.2.0/24"))
        self.assertNotEqual(self.compile(*rules), (rewritten, providers))
        self.assertEqual(self.compiled[-2:], [["172.16.0.0/12"], ["192.0.2.0/24"]])

    def test_ipv6_only_category_gets_empty_ipv4_provider(self):
        self.source.write_bytes(category("V6", "2001:db8::/32"))
        rules, providers = self.compile("GEOIP,v6,DIRECT,no-resolve")
        name, provider = next(iter(providers.items()))
        self.assertEqual(rules, [f"RULE-SET,{name},DIRECT,no-resolve"])
        self.assertEqual(provider["format"], "text")
        self.assertEqual(Path(provider["path"]).read_bytes(), b"")
        self.assertEqual(self.compiled, [])

    def test_shared_provider_keeps_ipv6_and_uses_a_separate_cache(self):
        self.source.write_bytes(category("PRIVATE", "10.0.0.0/8", "fc00::/7"))
        rule = "GEOIP,private,TRANSIT,no-resolve"
        _, ipv4 = self.compile(rule)
        rewritten, both = self.compile(rule, include_ipv6=True)
        self.assertNotEqual(ipv4, both)
        self.assertEqual(self.compiled, [["10.0.0.0/8"], ["10.0.0.0/8", "fc00::/7"]])
        self.assertEqual(self.compile(rule, include_ipv6=True), (rewritten, both))
        self.assertEqual(len(self.compiled), 2)

    def test_rejects_missing_and_inverted_categories(self):
        self.source.write_bytes(category("INVERTED", "203.0.113.0/24", reverse=True))
        with self.assertRaisesRegex(ValueError, "absent"):
            self.compile("GEOIP,absent,DIRECT")
        with self.assertRaisesRegex(ValueError, "Инвертированный"):
            self.compile("GEOIP,inverted,DIRECT")
        with self.assertRaisesRegex(ValueError, "!inverted"):
            self.compile("GEOIP,!inverted,DIRECT")
        self.assertEqual(self.compiled, [])

    def test_non_geoip_rules_need_no_source_or_cache(self):
        rules = ["GEOSITE,private,DIRECT", "OR,((NETWORK,udp),(NETWORK,tcp)),POOL", "MATCH,POOL"]
        self.assertEqual(self.compile(*rules), (rules, {}))
        self.assertFalse(self.exports.exists())


    def test_scenario_geoip_prepares_and_reuses_runtime_cache_for_shared_source(self):
        node = {"provider_profile": {"rules": ["GEOIP,ru,DIRECT,no-resolve", "MATCH,DIRECT"]}}
        progress = []

        def download(path):
            path.write_bytes(category("RU", "203.0.113.0/24", "2001:db8::/32"))

        with (patch.object(runtime, "ROOT", self.root / "profile-runtime"),
              patch.object(runtime, "_download_geo", side_effect=download) as fetch,
              patch.object(runtime, "_binary", return_value="mihomo")):
            runtime.prepare_scenario_geoip(node, progress.append)
            rewritten, providers = runtime.compile_provider_geoip(node["provider_profile"]["rules"])
            fetch.assert_called_once()
            self.assertEqual(fetch.call_args.args[0].name, "GeoIP.dat")
            self.assertEqual(list(runtime.cached_geoip_networks("ru")), ["203.0.113.0/24"])

        self.assertEqual(self.compiled, [["203.0.113.0/24", "2001:db8::/32"]])
        provider = next(iter(providers))
        self.assertEqual(rewritten, [f"RULE-SET,{provider},DIRECT,no-resolve", "MATCH,DIRECT"])
        self.assertTrue(progress)

    def test_profile_generation_changes_when_the_shared_geoip_source_changes(self):
        node = {"provider_profile": {"rules": ["GEOIP,ru,DIRECT", "MATCH,DIRECT"]},
                "proxy": {"name": "Shared GeoIP", "port": 18600}}
        self.source.write_bytes(category("RU", "203.0.113.0/24"))

        def launch(home, _name, model, _port, **_):
            return SimpleNamespace(home=home, process=SimpleNamespace(poll=lambda: None), model=model)

        with (patch.object(runtime, "ROOT", self.root / "profile-runtime"),
              patch.object(runtime, "_INSTANCES", {}),
              patch.object(runtime, "_prepare"),
              patch.object(runtime, "_check_config"),
              patch.object(runtime, "_stop"),
              patch.object(runtime, "_launch", side_effect=launch) as start):
            self.assertTrue(runtime.ensure(node))
            home = start.call_args.args[0]
            self.assertTrue(runtime.ensure(node))
            start.assert_called_once()

            self.source.write_bytes(category("RU", "203.0.113.0/24", "192.0.2.0/24"))
            self.assertTrue(runtime.ensure(node))
            self.assertEqual(start.call_count, 2)
            self.assertNotEqual(start.call_args.args[0], home)

    def test_scenario_geoip_shared_source_keeps_native_unsupported_category(self):
        self.source.write_bytes(category("INVERTED", "203.0.113.0/24", reverse=True))
        rules = ["GEOIP,inverted,DIRECT", "MATCH,DIRECT"]
        with (patch.object(runtime, "ROOT", self.root / "profile-runtime"),
              patch.object(runtime, "_binary", return_value="mihomo"),
              self.assertLogs(runtime._LOG, level="WARNING")):
            self.assertEqual(runtime.compile_provider_geoip(rules), (rules, {}))
        self.assertEqual(self.compiled, [])

    def test_scenario_geoip_reports_download_failure_without_runtime_side_effects(self):
        node = {"provider_profile": {"rules": ["GEOIP,ru,DIRECT", "MATCH,DIRECT"]}}
        with (patch.object(runtime, "_geo_asset", side_effect=OSError("download failed")),
              patch.object(runtime, "ensure", side_effect=AssertionError("runtime launch"))):
            with self.assertRaisesRegex(ValueError, "GeoIP"):
                runtime.prepare_scenario_geoip(node)


class CachedGeoIPNetworksTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(TemporaryDirectory()))
        self.source = self.root / "GeoIP.dat"
        self.enterContext(patch.object(runtime, "ROOT", self.root / "profile-runtime"))
        self.enterContext(patch.object(runtime, "_geo_asset", side_effect=AssertionError("network lookup on GET")))

    def test_reads_ipv4_only_and_ignores_other_categories(self):
        self.source.write_bytes(category("EXTRA", "198.51.100.0/24") +
                                category("PRIVATE", "10.0.0.0/8", "fc00::/7", "192.168.0.0/16"))
        actual = runtime.cached_geoip_networks("Private")
        self.assertIs(iter(actual), actual)
        self.assertEqual(list(actual), ["10.0.0.0/8", "192.168.0.0/16"])

    def test_uses_only_the_configured_profile_source_and_revision(self):
        self.source.write_bytes(category("RU", "203.0.113.0/24"))
        sources = {"GeoIP.dat": {"url": "https://example.test/geoip.dat", "revision": 3}}
        local = runtime._provider_geo_path(sources["GeoIP.dat"], "GeoIP.dat")
        local.parent.mkdir(parents=True)
        local.write_bytes(category("RU", "192.0.2.0/24"))
        local.with_suffix(".revision").write_text("2", encoding="ascii")
        with self.assertRaisesRegex(ValueError, "устарела"):
            runtime.cached_geoip_networks("ru", geo_sources=sources)
        local.with_suffix(".revision").write_text("3", encoding="ascii")
        self.assertEqual(list(runtime.cached_geoip_networks("ru", geo_sources=sources)), ["192.0.2.0/24"])
        self.assertEqual(list(runtime.cached_geoip_networks("ru")), ["203.0.113.0/24"])

    def test_missing_and_inverted_categories_do_not_return_partial_matches(self):
        with self.assertRaisesRegex(ValueError, "отсутствует"):
            runtime.cached_geoip_networks("private")
        self.source.write_bytes(category("INVERTED", "203.0.113.0/24", reverse=True))
        with self.assertRaisesRegex(ValueError, "private"):
            runtime.cached_geoip_networks("private")
        with self.assertRaisesRegex(ValueError, "Инвертированный"):
            runtime.cached_geoip_networks("inverted")
        with self.assertRaisesRegex(ValueError, "без инверсии"):
            runtime.cached_geoip_networks("!inverted")

    def test_does_not_reuse_an_old_offset_when_the_cache_file_changes(self):
        self.source.write_bytes(category("RU", "203.0.113.0/24"))
        old = runtime.cached_geoip_networks("ru")
        replacement = self.root / "new.dat"
        replacement.write_bytes(category("PRIVATE", "10.0.0.0/8") + category("RU", "192.0.2.0/24"))
        replacement.replace(self.source)
        with self.assertRaisesRegex(ValueError, "изменился"):
            next(old)
        self.assertEqual(list(runtime.cached_geoip_networks("ru")), ["192.0.2.0/24"])
