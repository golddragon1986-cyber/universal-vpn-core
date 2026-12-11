import gzip
from io import BytesIO
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from unittest.mock import patch
from urllib.error import HTTPError

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))
import component_versions as versions
import vpn_components as components


class VersionCatalogTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.cache = Path(directory.name) / "versions.json"
        for name, value in (("CACHE", self.cache), ("arch", lambda: "arm64"),
                            ("require_many", lambda *_: None), ("local_versions", lambda _: []),
                            ("write", lambda path, data: path.write_bytes(data))):
            self.enterContext(patch.object(versions, name, value))

    def test_compressed_releases_retain_full_history_and_digest_policy(self):
        def release(number, digest):
            tag = f"v1.{number}.0"
            return {"tag_name": tag, "assets": [{
                "name": f"sing-box-1.{number}.0-linux-arm64.tar.gz", "size": 20,
                "browser_download_url": "https://github.com/SagerNet/sing-box/releases/download/" + tag + "/asset",
                "digest": digest,
            }]}

        data = [release(i, "sha256:" + "1" * 64) for i in range(100)]
        data[1]["assets"][0]["digest"] = None
        data[2]["assets"][0]["browser_download_url"] = "https://other.invalid/binary"
        data[3]["prerelease"] = True
        data[4]["assets"][0]["name"] = "wrong.tar.gz"
        stream = BytesIO(gzip.compress(json.dumps(data).encode()))
        stream.headers = {"ETag": '"abc"', "Content-Encoding": "gzip"}
        with patch.object(versions, "request", return_value=stream) as get:
            items, etag = versions.github_versions("sing-box", [], None, time.monotonic() + 10)
        self.assertIn("per_page=100", get.call_args.args[0])
        self.assertEqual(get.call_args.kwargs["headers"], {"Accept-Encoding": "gzip"})
        self.assertEqual(etag, '"abc"')
        self.assertEqual(len(items), 97)
        self.assertEqual(items[-1]["version"], "v1.99.0")
        self.assertTrue(items[0]["installable"])
        self.assertFalse(items[1]["installable"])

    def test_musl_prefers_the_exact_asset_and_falls_back_only_if_absent(self):
        def asset(suffix, digest):
            name = f"sing-box-1.14.9-linux-arm64{suffix}.tar.gz"
            return {"name": name, "size": 20, "digest": digest,
                    "browser_download_url": "https://github.com/SagerNet/sing-box/releases/download/v1.14.9/" + name}

        base = asset("", "sha256:" + "1" * 64)
        musl = asset("-musl", "sha256:" + "2" * 64)
        glibc = asset("-glibc", "sha256:" + "3" * 64)

        def selected(abi, assets):
            raw = json.dumps([{"tag_name": "v1.14.9", "assets": assets}]).encode()
            with patch.object(versions, "sing_box_abi", return_value=abi):
                return versions.github_entries("sing-box", BytesIO(raw), None)[0]

        all_assets = [base, glibc, musl]
        candidate = selected("musl", all_assets)
        self.assertEqual(candidate["asset"], musl["name"])
        self.assertEqual(candidate["sha256"], "2" * 64)
        self.assertEqual(selected("default", all_assets)["asset"], base["name"])
        self.assertEqual(selected("musl", [base, glibc])["asset"], base["name"])
        self.assertFalse(selected("musl", [base, asset("-musl", None)])["installable"])

    def test_musl_rechecks_old_sing_box_metadata_without_discarding_other_etags(self):
        old = {"architecture": "arm64", "checked_at": "2026-10-12 12:00:00", "errors": {},
               "items": {key: [{"id": "github:v1", "version": "v1"}] for key in versions.REPOS},
               "etags": {key: '"old"' for key in versions.REPOS}}
        self.cache.write_text(json.dumps(old))
        calls = {}

        def fetch(key, previous, etag, deadline):
            calls[key] = (previous, etag)
            return [{"id": "github:v2", "version": "v2"}], '"new"'

        with patch.object(versions, "sing_box_abi", return_value="musl"), \
             patch.object(versions, "alpine_versions", return_value={}), \
             patch.object(versions, "github_versions", fetch):
            self.assertEqual(versions.catalog()["items"]["sing-box"], [])
            versions.catalog(True)
            self.assertEqual(calls["sing-box"], ([], None))
            self.assertEqual(calls["xray"][1], '"old"')
            versions.catalog(True)
            self.assertEqual(calls["sing-box"][1], '"new"')

    def test_conditional_revalidation_retries_a_transient_error_only(self):
        old = [{"id": "github:v1", "version": "v1"}]
        with patch.object(versions.time, "sleep"), \
             patch.object(versions, "request", side_effect=[TimeoutError(), HTTPError("", 304, "", {}, None)]) as get:
            result = versions.github_versions("xray", old, '"cached"', time.monotonic() + 10)
        self.assertEqual(get.call_count, 2)
        self.assertEqual(get.call_args.kwargs["headers"]["If-None-Match"], '"cached"')
        self.assertEqual(result, (old, '"cached"'))
        with patch.object(versions, "request", side_effect=HTTPError("", 403, "", {}, None)) as get:
            with self.assertRaises(HTTPError):
                versions.github_versions("xray", old, None, time.monotonic() + 10)
            get.assert_called_once()

    def test_sources_run_concurrently_and_cache_only_failures_by_source(self):
        barrier = threading.Barrier(4, timeout=3)
        def github(key, previous, etag, deadline):
            barrier.wait()
            return [{"id": "github:v1", "version": "v1", "sha256": key}], '"abc"'

        def alpine():
            barrier.wait()
            return {"openvpn": [{"id": "apk:2.7", "version": "2.7"}]}

        with patch.object(versions, "github_versions", github), patch.object(versions, "alpine_versions", alpine):
            first = versions.catalog(True)
        self.assertEqual(first["errors"], {})
        first["checked_at"] = "2026-10-12 12:00:00"
        self.cache.write_text(json.dumps(first))

        def new_github(key, previous, etag, deadline):
            if key == "xray":
                raise TimeoutError("test")
            return [{"id": "github:v2", "version": "v2"}], '"def"'

        with patch.object(versions, "github_versions", new_github), \
             patch.object(versions, "alpine_versions", side_effect=OSError("test")):
            versions.catalog(True)
            second = versions.catalog(True)
        self.assertEqual(second["stale"], {"openvpn": first["checked_at"], "xray": first["checked_at"]})
        self.assertEqual(set(second["errors"]), {"xray", "alpine"})
        self.assertEqual(second["items"]["xray"], first["items"]["xray"])
        self.assertEqual(second["items"]["mihomo"][0]["version"], "v2")
        self.assertEqual(second["etags"]["xray"], '"abc"')
        self.assertEqual(versions.catalog(), second)
        with patch.object(components, "installed_components", return_value=[]), \
             patch.object(components, "used_bytes", side_effect=AssertionError("unexpected du")):
            public = versions.public_catalog()
        self.assertNotIn("etags", public)
        self.assertNotIn("sha256", public["items"]["xray"][0])
        self.assertEqual(public["stale"], second["stale"])

    def test_deadline_prevents_a_late_result_overwriting_the_next_check(self):
        release = threading.Event()
        stopped = threading.Event()

        def slow():
            try:
                release.wait(timeout=5)
                return {"openvpn": [{"id": "apk:late"}]}
            finally:
                stopped.set()

        try:
            with patch.object(versions, "CATALOG_TIMEOUT", .15), \
                 patch.object(versions, "alpine_versions", slow), \
                 patch.object(versions, "github_versions", return_value=([], None)):
                result = versions.catalog(True)
            self.assertIn("alpine", result["errors"])
            self.assertFalse(stopped.is_set())
        finally:
            release.set()
        self.assertTrue(stopped.wait(1))
        self.assertEqual(versions.catalog(), result)

    def test_invalid_or_different_architecture_cache_is_not_reused(self):
        for value in (b"{", b'{"architecture":"amd64","items":{"xray":[{"id":"github:v1"}]}}'):
            self.cache.write_bytes(value)
            self.assertTrue(versions.catalog()["unchecked"])

    def test_batched_alpine_versions_preserve_multiple_matches(self):
        result = subprocess.CompletedProcess([], 0, """openvpn-2.7.10-r0 aarch64
openvpn-2.7.9-r0 aarch64
openvpn-2.7.9-r0 aarch64
openvpn-doc-2.7.9-r0 aarch64
wireguard-tools-wg-1.0.20260223-r0 aarch64
libcrypto3-3.5.0-r1 aarch64
""")
        with patch.object(subprocess, "run", return_value=result) as run:
            items = versions.alpine_versions()
        self.assertEqual(run.call_count, 3)
        self.assertEqual([x["version"] for x in items["openvpn"]], ["2.7.10-r0", "2.7.9-r0"])
        self.assertEqual(items["wireguard-tools"][0]["id"], "apk:1.0.20260223-r0")
        self.assertIn("libcrypto3", items)
        self.assertNotIn("python3", items)

    def test_reading_identical_local_versions_needs_no_apk_comparison(self):
        with patch.object(subprocess, "run") as run:
            self.assertFalse(versions.newer_version({"id": "apk:2.7.10-r0", "version": "2.7.10-r0"}, "2.7.10-r0"))
            run.assert_not_called()

    def test_update_does_not_assume_stale_version_is_current(self):
        state = [{"id": "xray", "version": "2", "installed": True}]
        with patch.object(components, "installed_components", return_value=state), \
             patch.object(versions, "catalog", return_value={"errors": {"xray": "test timeout"}}), \
             patch.object(versions, "install") as install:
            with self.assertRaisesRegex(ValueError, "test timeout"):
                components.change("xray", "update")
            install.assert_not_called()
