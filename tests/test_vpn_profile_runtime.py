from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
import io
import json
from pathlib import Path
import sys
import tempfile
from threading import Event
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


def bittorrent_model():
    return model(
        rules=["DOMAIN,blocked.test,REJECT", "MATCH,PROFILE-POOL"],
        bittorrent_positions=[1], omitted_rules=["bittorrent"],
        sniffer={"enable": False, "override-destination": False},
    )


class VpnProfileLifecycleTests(unittest.TestCase):
    def setUp(self):
        stack = ExitStack()
        self.addCleanup(stack.close)
        root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        self.db = {"nodes": []}
        stack.enter_context(patch.object(runtime, "ROOT", root))
        stack.enter_context(patch.dict(runtime._INSTANCES, {}, clear=True))
        stack.enter_context(patch.dict(runtime._MANUAL_CHECKS, {}, clear=True))
        stack.enter_context(patch.dict(runtime._MANUAL_TEMPORARY, {}, clear=True))
        stack.enter_context(patch.object(runtime, "_check_config"))
        stack.enter_context(patch("proxy_manager.read", return_value=self.db))
        self.required = stack.enter_context(patch("profile_requirements.required_profiles", return_value=set()))
        self.launch = stack.enter_context(patch.object(runtime, "_launch", side_effect=self.launch_profile))
        self.stop = stack.enter_context(patch.object(runtime, "_stop"))

    def add_profile(self, name, *, enabled=False):
        entry = node()
        entry["proxy"].update(name=name, port=18600 + len(self.db["nodes"]))
        entry["balance"] = enabled
        self.db["nodes"].append(entry)
        return entry

    @staticmethod
    def launch_profile(home, name, profile, port, *, bittorrent):
        return runtime._Instance(home, name, profile, port, Mock(poll=Mock(return_value=None)), bittorrent=bittorrent)

    def test_reconcile_stops_only_profiles_that_are_no_longer_required(self):
        self.add_profile("enabled", enabled=True)
        self.add_profile("referenced")
        unused = self.add_profile("unbound")
        self.assertTrue(runtime.ensure(unused))
        old = runtime._INSTANCES["unbound"]
        self.launch.reset_mock()

        self.required.return_value = {"enabled", "referenced"}
        self.assertEqual(runtime.reconcile(self.db), [])
        self.assertEqual(set(runtime._INSTANCES), {"enabled", "referenced"})
        self.assertEqual({call.args[1] for call in self.launch.call_args_list}, {"enabled", "referenced"})
        self.stop.assert_called_once_with(old)
        self.assertEqual(runtime.reconcile(self.db), [])
        self.assertEqual(self.launch.call_count, 2)

    def test_unbound_manual_profile_stops_when_probe_raises(self):
        self.add_profile("temporary")
        with self.assertRaisesRegex(RuntimeError, "probe failed"):
            with runtime.manual_check(["temporary", "temporary"]):
                started = runtime._INSTANCES["temporary"]
                raise RuntimeError("probe failed")

        self.assertNotIn("temporary", runtime._INSTANCES)
        self.launch.assert_called_once()
        self.stop.assert_called_once_with(started)

    def test_failed_second_start_releases_an_already_started_temporary_profile(self):
        self.add_profile("one")
        self.add_profile("two")
        started = []

        def launch(home, name, profile, port, *, bittorrent):
            if started:
                raise ValueError("could not start profile")
            instance = self.launch_profile(home, name, profile, port, bittorrent=bittorrent)
            started.append(instance)
            return instance

        self.launch.side_effect = launch
        with self.assertRaisesRegex(ValueError, "could not start profile"):
            with runtime.manual_check(["one", "two"]):
                self.fail("probe ran despite startup failure")

        self.assertFalse(runtime._INSTANCES)
        self.stop.assert_called_once_with(started[0])
        self.assertFalse(runtime._MANUAL_CHECKS)

    def test_overlapping_checks_share_profile_and_reconcile_keeps_it_until_last_exit(self):
        self.add_profile("shared")
        ready = [Event(), Event()]
        release = [Event(), Event()]

        def check(index):
            with runtime.manual_check(["shared"]):
                profile = runtime._INSTANCES["shared"]
                ready[index].set()
                self.assertTrue(release[index].wait(4), "test did not release manual check")
                return profile

        with ThreadPoolExecutor(max_workers=2) as pool:
            first = pool.submit(check, 0)
            try:
                self.assertTrue(ready[0].wait(2), "first check did not start")
                second = pool.submit(check, 1)
                self.assertTrue(ready[1].wait(2), "checks could not overlap")
                self.assertEqual(runtime.reconcile(self.db), [])
                running = runtime._INSTANCES["shared"]
                release[0].set()
                self.assertIs(first.result(timeout=2), running)
                self.assertIs(runtime._INSTANCES["shared"], running)
                self.stop.assert_not_called()
                release[1].set()
                self.assertIs(second.result(timeout=2), running)
            finally:
                for event in release:
                    event.set()

        self.assertNotIn("shared", runtime._INSTANCES)
        self.launch.assert_called_once()
        self.stop.assert_called_once_with(running)

    def test_manual_check_keeps_profile_bound_before_final_exit(self):
        self.add_profile("newly-bound")
        with runtime.manual_check(["newly-bound"]):
            running = runtime._INSTANCES["newly-bound"]
            self.required.return_value = {"newly-bound"}

        self.assertIs(runtime._INSTANCES["newly-bound"], running)
        self.stop.assert_not_called()

    def test_distinct_cold_checks_wait_until_the_previous_profile_has_stopped(self):
        self.add_profile("cold-one")
        self.add_profile("cold-two")
        waiting = Event()
        wait = runtime._MANUAL_SLOT.wait

        def watch_wait(*args, **kwargs):
            waiting.set()
            return wait(*args, **kwargs)

        def other_check():
            with runtime.manual_check(["cold-two"]):
                self.assertEqual(set(runtime._INSTANCES), {"cold-two"})
                self.stop.assert_called_once_with(first)
                return runtime._INSTANCES["cold-two"]

        with patch.object(runtime._MANUAL_SLOT, "wait", side_effect=watch_wait), ThreadPoolExecutor(max_workers=1) as pool:
            with runtime.manual_check(["cold-one"]):
                first = runtime._INSTANCES["cold-one"]
                second = pool.submit(other_check)
                self.assertTrue(waiting.wait(2), "second cold check did not reach the slot")
                self.assertFalse(second.done())
                self.assertEqual(set(runtime._INSTANCES), {"cold-one"})
                self.launch.assert_called_once()
            last = second.result(timeout=2)

        self.assertFalse(runtime._INSTANCES)
        self.assertFalse(runtime._MANUAL_TEMPORARY)
        self.assertEqual([call.args[0] for call in self.stop.call_args_list], [first, last])

    def test_proxy_delay_endpoint_starts_unbound_profile_around_manual_probe(self):
        import manage_ru_blocked

        self.add_profile("manual-endpoint")
        handler = object.__new__(manage_ru_blocked.Handler)
        handler.path = "/api/proxy-delay?name=manual-endpoint"
        handler.send_json = Mock()

        def check(name):
            self.assertEqual(name, "manual-endpoint")
            self.assertIn(name, runtime._INSTANCES)
            return 42

        # Assert in the call record too, since VpnProbe maps any probe exception to -1.
        with patch.object(manage_ru_blocked, "check_proxy_delay", side_effect=check) as probe:
            handler._get()

        probe.assert_called_once_with("manual-endpoint")
        handler.send_json.assert_called_once_with({"node": "manual-endpoint", "delay": 42})
        self.assertNotIn("manual-endpoint", runtime._INSTANCES)
        self.stop.assert_called_once()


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

    def test_priority_targets_use_fixed_loopback_listeners_or_the_exact_native_proxy(self):
        source = model()
        source["proxies"]["a"] = {"name": "PROFILE-OUT-1", "type": "vless", "server": "test.example",
                                   "reality-opts": {"public-key": "test-key"}, "udp": True}
        saved = node(source)
        config = runtime._config(source, saved["proxy"], Path("/tmp/profile"))
        with patch.object(runtime, "profile_model", return_value=source):
            direct = runtime.priority_proxy(saved, "DIRECT")
            pool = runtime.priority_proxy(saved, "PROFILE-POOL")
            native = runtime.priority_proxy(saved, "PROFILE-OUT-1")
        for alias, target in ((direct, "DIRECT"), (pool, "PROFILE-POOL")):
            listener = next(item for item in config["listeners"] if item["proxy"] == target)
            self.assertEqual(listener["port"], alias["port"])
            self.assertEqual(listener["listen"], alias["server"])
            self.assertTrue(listener["udp"])
            self.assertTrue(alias["udp"])
            self.assertNotEqual(config["socks-port"], alias["port"])
        self.assertEqual(len(config["listeners"]), 2)
        self.assertEqual(len({direct["name"], pool["name"], native["name"]}), 3)
        self.assertEqual({key: value for key, value in native.items() if key != "name"},
                         {key: value for key, value in source["proxies"]["a"].items() if key != "name"})
        native["reality-opts"]["public-key"] = "changed"
        self.assertEqual(source["proxies"]["a"]["reality-opts"]["public-key"], "test-key")

    def test_profile_allocation_avoids_ports_reserved_for_both_priority_listeners(self):
        blocked_port = runtime._priority_ports(18600)["DIRECT"]
        other = {"proxy": {"name": "another-local-service", "server": "127.0.0.1", "port": blocked_port}}
        with patch.object(runtime, "_available_ports", return_value=True) as available:
            profile = runtime.profile_proxy("selected-profile", [other])
        self.assertEqual(profile["port"], 18601)
        available.assert_called_once_with(runtime._profile_ports(18601))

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
        self.assertEqual(runtime._geo_assets(model(rules=['SRC-GEOIP,private,DIRECT'])), {"GeoIP.dat"})
        self.assertEqual(runtime._geo_assets(model()), set())

    def test_prepare_uses_shared_mrs_and_keeps_geoip_available_in_the_profile_home(self):
        profile = model(rules=["GEOSITE,category-ru,DIRECT", "GEOIP,ru,DIRECT,no-resolve"],
                        dns={"nameserver-policy": {"geosite:category-ru": "https://ru.example/dns-query"}})
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            home = root / "runtime"
            site, ip, mrs = (root / name for name in ("GeoSite.dat", "geoip.dat", "ru.mrs"))
            for path in (site, ip, mrs):
                path.write_bytes(b"fixture")
            provider = {"type": "file", "format": "mrs", "behavior": "domain", "path": str(mrs)}
            with (patch.object(runtime, '_geo_asset', side_effect={"GeoSite.dat": site, "GeoIP.dat": ip}.__getitem__),
                  patch.object(runtime, '_binary', return_value='mihomo'),
                  patch('profile_geosite.export', return_value={'category-ru': {'PROFILE-RU': provider}}),
                  patch.object(Path, 'symlink_to', autospec=True) as symlink):
                runtime._prepare(home, profile, node()['proxy'])
            config = json.loads((home / 'config.json').read_bytes())
            self.assertIn('RULE-SET,PROFILE-RU,DIRECT', config['rules'])
            self.assertIn('GEOIP,ru,DIRECT,no-resolve', config['rules'])
            self.assertEqual(config['dns']['nameserver-policy'], {'rule-set:PROFILE-RU': 'https://ru.example/dns-query'})
            self.assertEqual(Path(config['rule-providers']['PROFILE-RU']['path']), home / 'ru.mrs')
            symlink.assert_any_call(home / 'ru.mrs', mrs.resolve())
            symlink.assert_any_call(home / 'GeoIP.dat', ip.resolve())
            self.assertEqual(symlink.call_count, 2)

    def test_profile_waits_for_all_nonempty_rule_providers(self):
        home = Path('runtime')
        with patch.object(runtime, '_request', side_effect=[
            {'providers': None},
            {'providers': {'PROFILE-SITE': None}},
            {'providers': {'PROFILE-SITE': {'ruleCount': 3}, 'PROFILE-EXTRA': {'ruleCount': 0}}},
            {'providers': {'PROFILE-SITE': {'ruleCount': 3}, 'PROFILE-EXTRA': {'ruleCount': 1}}},
        ]) as request:
            self.assertTrue(runtime._rule_providers_ready(home, []))
            request.assert_not_called()
            self.assertFalse(runtime._rule_providers_ready(home, ['PROFILE-SITE', 'PROFILE-EXTRA']))
            self.assertFalse(runtime._rule_providers_ready(home, ['PROFILE-SITE', 'PROFILE-EXTRA']))
            self.assertFalse(runtime._rule_providers_ready(home, ['PROFILE-SITE', 'PROFILE-EXTRA']))
            self.assertTrue(runtime._rule_providers_ready(home, ['PROFILE-SITE', 'PROFILE-EXTRA']))
            request.assert_called_with(home, 'GET', '/providers/rules', timeout=0.25)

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

    def test_bittorrent_config_keeps_rules_positions_and_upstream_sniffer_controls(self):
        profile = bittorrent_model()
        proxy = node()["proxy"]
        home = Path("/tmp/profile")
        base = runtime._config(profile, proxy, home, bittorrent=False)
        native = runtime._config(profile, proxy, home, bittorrent=True)
        self.assertEqual(base["rules"], profile["rules"])
        self.assertEqual(native["rules"], ["DOMAIN,blocked.test,REJECT",
                                            "PROTOCOL,bittorrent,DIRECT", "MATCH,PROFILE-POOL"])
        self.assertEqual(base["sniffer"], {"enable": False, "override-destination": False})
        self.assertEqual(native["sniffer"], {**base["sniffer"], "bittorrent": True})
        self.assertNotIn("bittorrent", profile["sniffer"])
        self.assertEqual(runtime.profile_omitted_rules(profile, bittorrent=False), ["bittorrent"])
        self.assertEqual(runtime.profile_omitted_rules(profile, bittorrent=True), [])
        del profile["bittorrent_positions"]
        self.assertEqual(runtime.profile_omitted_rules(profile), ["bittorrent"])

    def test_bittorrent_capability_uses_binary_stat_and_accepts_combined_marker(self):
        native = Mock(returncode=0, stdout="Mihomo uvpnc-reality-version+uvpnc-bittorrent linux", stderr="")
        stock = Mock(returncode=0, stdout="Mihomo Linux", stderr="")
        profile = bittorrent_model()
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "mihomo"
            path.write_bytes(b"synthetic native")
            with patch.object(runtime, "_binary", return_value=str(path)), patch.object(
                runtime.subprocess, "run", side_effect=[native, stock],
            ) as version:
                self.assertTrue(runtime._use_bittorrent(profile))
                self.assertTrue(runtime._use_bittorrent(profile))
                version.assert_called_once()
                path.write_bytes(b"synthetic stock binary with a different signature")
                self.assertFalse(runtime._use_bittorrent(profile))
                self.assertEqual(version.call_count, 2)

    def test_upgrade_and_downgrade_render_the_correct_variant_of_saved_rules(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary)
            saved = node(bittorrent_model())
            name, port = saved["proxy"]["name"], saved["proxy"]["port"]
            legacy_profile = dict(saved["provider_profile"])
            del legacy_profile["bittorrent_positions"]
            legacy = node(legacy_profile)

            def start(home, name, model, port, *, bittorrent):
                return runtime._Instance(home, name, model, port, Mock(poll=Mock(return_value=None)),
                                         bittorrent=bittorrent)

            with patch.object(runtime, "ROOT", path), patch.dict(runtime._INSTANCES, {}, clear=True), \
                    patch.object(runtime, "_check_config"), patch.object(runtime, "_launch", side_effect=start) as launch, \
                    patch.object(runtime, "_use_bittorrent", return_value=False) as capability:
                self.assertTrue(runtime.ensure(legacy))
                base_home = runtime._INSTANCES[name].home
                self.assertTrue(runtime.ensure(saved))
                launch.assert_called_once()

                capability.return_value = True
                self.assertTrue(runtime.ensure(saved))
                native_home = runtime._INSTANCES[name].home
                self.assertNotEqual(base_home, native_home)
                self.assertIn(b"PROTOCOL,bittorrent,DIRECT", (native_home / "config.json").read_bytes())

                capability.return_value = False
                self.assertIn("PROTOCOL,bittorrent,DIRECT", runtime.running_profile_rules(saved)[0])
                self.assertTrue(runtime.ensure(saved))
                self.assertEqual(runtime._INSTANCES[name].home, base_home)
                self.assertNotIn(b"PROTOCOL,bittorrent,DIRECT", (base_home / "config.json").read_bytes())
                self.assertEqual(runtime.running_profile_rules(saved)[1], ["bittorrent"])
                self.assertEqual(launch.call_count, 3)
                self.assertEqual(launch.call_args.args[3], port)
