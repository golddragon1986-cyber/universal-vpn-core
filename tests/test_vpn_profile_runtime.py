import io
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))

import vpn_profile_runtime as runtime


def model(**overrides):
    return {
        "policy": {
            "fallback_tag": "",
            "candidate_tags": ["a", "b"],
            "observe_tags": ["a", "b"],
            "expected": 2,
            "max_rtt_ms": 0,
            "tolerance": 0,
            "cost_by_tag": {},
            "baselines_ms": [],
            "probe": {"mode": "burst", "sampling": 2, "interval_seconds": 30,
                      "timeout_seconds": 2, "url": "https://probe.example/health",
                      "connectivity": ""},
        },
        "proxies": {"a": {"name": "PROFILE-OUT-1", "type": "direct"},
                    "b": {"name": "PROFILE-OUT-2", "type": "direct"}},
        "rules": ["DOMAIN,example.test,PROFILE-POOL"],
        "default_target": "PROFILE-OUT-1",
        "fallback_target": "PROFILE-OUT-1",
        **overrides,
    }


def node(policy=None):
    return {"provider_profile": policy or model(), "proxy": {
        "name": "example-profile", "type": "socks5", "server": "127.0.0.1",
        "port": 18601, "udp": True,
    }}


class VpnProfileRuntimeTests(unittest.TestCase):
    def test_scoped_config_retains_rules_and_hosts_and_uses_a_file_provider(self):
        profile = model(hosts={"router.test": "192.0.2.1"})
        config = runtime._config(profile, node()["proxy"], Path("/tmp/profile"))
        self.assertEqual(config["rules"], ["DOMAIN,example.test,PROFILE-POOL", "MATCH,PROFILE-OUT-1"])
        self.assertEqual(config["hosts"], profile["hosts"])
        self.assertEqual(config["proxy-providers"][runtime.POOL_PROVIDER]["type"], "file")
        self.assertEqual(config["proxy-groups"][0]["strategy"], "round-robin")
        self.assertEqual(config["socks-port"], 18601)
        self.assertFalse(config["allow-lan"])
        self.assertNotIn("external-controller", config)

    def test_pool_uses_default_proxy_and_keeps_aliases_separate(self):
        profile = model()
        self.assertEqual(runtime._pool(profile, ())["proxies"][0]["type"], "direct")
        self.assertEqual(runtime._pool(model(fallback_target="REJECT"), ())["proxies"][0]["type"], "reject")
        candidates = runtime._pool(profile, ("a", "b"))["proxies"]
        self.assertEqual(len({entry["name"] for entry in candidates}), 2)
        self.assertTrue(all(entry["name"].startswith("PROFILE-PICK-") for entry in candidates))
        self.assertEqual(profile["proxies"]["a"]["name"], "PROFILE-OUT-1")

    def test_profile_proxy_keeps_current_port_and_avoids_existing_bridges(self):
        saved = node()
        existing = runtime.profile_proxy("example-profile", [saved])
        self.assertEqual(existing["port"], 18601)
        fallback_proc_socket = Mock()
        fallback_proc_socket.__enter__ = Mock(return_value=Mock())
        fallback_proc_socket.__exit__ = Mock()
        another = {"proxy": {"name": "bridge", "server": "::1", "port": 18600}}
        with patch.object(runtime.socket, "socket", return_value=fallback_proc_socket):
            new_proxy = runtime.profile_proxy("new-profile", [saved, another])
        self.assertEqual(new_proxy["port"], 18602)
        self.assertTrue(new_proxy["udp"])

    def test_completed_observations_replace_provider_pool_while_process_stays_up(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary)
            instance = runtime._Instance(path, "example-profile", model(), 18601,
                                         Mock(poll=Mock(return_value=None)))
            def updated(home, method, uri):
                self.assertEqual((home, method, uri),
                                 (path, "PUT", "/providers/proxies/" + runtime.POOL_PROVIDER))
                instance.stopped.set()

            with patch.object(runtime, "_delay", return_value=40), patch.object(runtime, "_request", updated):
                runtime._observe(instance)
            self.assertIn(b"PROFILE-PICK-", (path / "pool.json").read_bytes())
            expected = runtime._pool(instance.model, ("a", "b"))
            self.assertEqual((path / "pool.json").read_bytes(), runtime._bytes(expected))
            instance.process.terminate.assert_not_called()

    def test_validation_failure_keeps_previous_profile_running(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary)
            found = node()
            name = found["proxy"]["name"]
            previous = runtime._Instance(path / "previous", name, model(), 18601,
                                         Mock(poll=Mock(return_value=None)))
            with patch.object(runtime, "ROOT", path), patch.dict(runtime._INSTANCES, {name: previous}):
                with patch.object(runtime, "_check_config", side_effect=ValueError("invalid")):
                    with self.assertRaisesRegex(ValueError, "invalid"):
                        runtime.ensure(found)
                self.assertIs(runtime._INSTANCES[name], previous)
            previous.process.terminate.assert_not_called()

    def test_geo_assets_detect_nested_routes_and_dns_geosite(self):
        profile = model(rules=["AND,((NETWORK,TCP),(GEOIP,ru)),PROFILE-POOL"],
                        dns={"nameserver-policy": {"geosite:category-ru": "https://dns.test"}})
        self.assertEqual(runtime._geo_assets(profile), {"GeoIP.dat", "GeoSite.dat"})
        self.assertTrue(runtime._config(profile, node()["proxy"], Path("/tmp/profile"))["geodata-mode"])
        self.assertEqual(runtime._geo_assets(model()), set())

    def test_geo_assets_reuse_global_data_and_cache_one_official_download(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary)
            existing_ip = path / "geoip.dat"
            existing_ip.write_bytes(b"global")
            with patch.object(runtime, "ROOT", path / "profile-runtime"), patch.object(
                runtime, "urlopen", return_value=io.BytesIO(b"official cached sample"),
            ) as request:
                cached_site = runtime._geo_asset("GeoSite.dat")
                self.assertEqual(runtime._geo_asset("GeoSite.dat"), cached_site)
                self.assertEqual(runtime._geo_asset("GeoIP.dat"), existing_ip)
            self.assertEqual(cached_site.read_bytes(), b"official cached sample")
            request.assert_called_once_with(runtime._GEO_RELEASE + "geosite.dat", timeout=20)

    def test_geo_download_retries_via_fixed_mirror_after_oversized_response(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "GeoSite.dat"
            with patch.object(runtime, "_GEO_MAX_BYTES", 8), patch.object(
                runtime, "urlopen", side_effect=[io.BytesIO(b"too big asset"), io.BytesIO(b"geo")],
            ) as request:
                runtime._download_geo(path)
            self.assertEqual(path.read_bytes(), b"geo")
            self.assertEqual([call.args[0] for call in request.call_args_list], [
                runtime._GEO_RELEASE + "geosite.dat", runtime._GEO_MIRROR + "geosite.dat",
            ])

    def test_process_start_failure_restores_previous_profile(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary)
            saved = node()
            name, port = saved["proxy"]["name"], saved["proxy"]["port"]
            previous = runtime._Instance(path / "previous", name, model(), port,
                                         Mock(poll=Mock(return_value=None)))
            restored = runtime._Instance(previous.home, name, previous.model, port, Mock())
            with patch.object(runtime, "ROOT", path), patch.dict(runtime._INSTANCES, {name: previous}):
                with patch.object(runtime, "_check_config"), patch.object(
                    runtime, "_launch", side_effect=[ValueError("new process failed"), restored],
                ) as launch:
                    with self.assertRaisesRegex(ValueError, "new process failed"):
                        runtime.ensure(saved)
                self.assertIs(runtime._INSTANCES[name], restored)
                self.assertFalse(launch.call_args_list[0].args[0].exists())
                self.assertEqual(launch.call_args_list[1].args, (previous.home, name, previous.model, port))
            previous.process.terminate.assert_called_once()
