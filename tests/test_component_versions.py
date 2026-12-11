import gzip
import hashlib
from io import BytesIO
import json
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import unittest
import zipfile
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
                            ("sing_box_abi", lambda: "default"),
                            ("require_many", lambda *_: None), ("local_versions", lambda _: []),
                            ("write", lambda path, data: path.write_bytes(data))):
            self.enterContext(patch.object(versions, name, value))

    def download(self, component, data, digest=None):
        response = BytesIO(data)
        response.headers = {"Content-Length": str(len(data))}
        item = {"url": "https://github.com/" + versions.REPOS[component] + "/releases/download/v1/test",
                "sha256": digest or hashlib.sha256(data).hexdigest()}
        with patch.object(versions, "request", return_value=response), \
             patch.object(versions, "binary_budget") as budget, patch.object(versions, "require"):
            binary = versions.download(component, item, self.cache.parent)
        result = binary.read_bytes()
        self.assertEqual(budget.call_args.args, (component, self.cache.parent, 0, len(result)))
        return result

    @staticmethod
    def tar_archive(files):
        buf = BytesIO()
        with tarfile.open(fileobj=buf, mode="w:gz") as archive:
            for name, body in files:
                info = tarfile.TarInfo(name)
                info.size = len(body)
                archive.addfile(info, BytesIO(body))
        return buf.getvalue()

    def test_sing_box_download_reads_compressed_archive_once(self):
        body = b"binary" * 200000
        data = self.tar_archive([("LICENSE", b"a"), ("dir/sing-box", body), ("README", b"b")])
        with patch.object(tarfile, "open", wraps=tarfile.open) as opened, \
             patch.object(tarfile.TarFile, "getmembers", side_effect=AssertionError("second pass")):
            self.assertEqual(self.download("sing-box", data), body)
        opened.assert_called_once_with(self.cache.parent / "release", "r|gz")

    def test_sing_box_rejects_missing_late_duplicate_oversize_and_wrong_digest(self):
        binary = ("one/sing-box", b"binary")
        other = ("other", b"metadata")
        for files in ([other], [binary, other, ("two/sing-box", b"second")], [("sing-box", b"x" * 2049)]):
            with self.subTest(files=[name for name, _ in files]), \
                 patch.object(versions, "MAX_BINARY", 2048), patch.object(Path, "chmod") as chmod:
                with self.assertRaisesRegex(ValueError, "архив sing-box"):
                    self.download("sing-box", self.tar_archive(files))
                chmod.assert_not_called()
        data = self.tar_archive([binary])
        with patch.object(tarfile, "open") as opened, self.assertRaisesRegex(ValueError, "SHA256"):
            self.download("sing-box", data, "0" * 64)
        opened.assert_not_called()

    def test_gzip_and_zip_downloads_keep_the_same_size_checks(self):
        body = b"binary data"
        self.assertEqual(self.download("mihomo", gzip.compress(body)), body)
        buf = BytesIO()
        with zipfile.ZipFile(buf, "w") as archive:
            archive.writestr("dir/xray", body)
        self.assertEqual(self.download("xray", buf.getvalue()), body)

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

        def alpine(*, refresh_index):
            barrier.wait()
            return {"openvpn": [{"id": "apk:2.7", "version": "2.7"}]}

        with patch.object(versions, "github_versions", github), patch.object(versions, "alpine_versions", alpine):
            first = versions.catalog(True)
        self.assertEqual(first["errors"], {})
        first["checked_at"] = "2026-10-12 12:00:00"
        first["apk_index"]["checked_at"] = "2026-10-11 12:00:00"
        self.cache.write_text(json.dumps(first))

        def new_github(key, previous, etag, deadline):
            if key == "xray":
                raise TimeoutError("test")
            return [{"id": "github:v2", "version": "v2"}], '"def"'

        with patch.object(versions, "github_versions", new_github), \
             patch.object(versions, "alpine_versions", side_effect=OSError("test")):
            versions.catalog(True)
            second = versions.catalog(True)
        self.assertEqual(second["stale"], {"openvpn": first["apk_index"]["checked_at"], "xray": first["checked_at"]})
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

        def slow(*, refresh_index):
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
        self.assertIn('--no-network',run.call_args_list[1].args[0])
        self.assertNotIn('--no-network',run.call_args_list[2].args[0])
        self.assertEqual(run.call_count, 3)
        self.assertEqual([x["version"] for x in items["openvpn"]], ["2.7.10-r0", "2.7.9-r0"])
        self.assertEqual(items["wireguard-tools"][0]["id"], "apk:1.0.20260223-r0")
        self.assertIn("libcrypto3", items)
        self.assertNotIn("python3", items)

    def test_successful_index_expires_from_download_not_from_last_read(self):
        with patch.object(versions, "github_versions", return_value=([], None)), \
             patch.object(components, "package_versions", return_value={"openvpn": ["2.7.10-r0"]}) as packages, \
             patch.object(versions, "apk_index_signature", return_value="one") as signature, \
             patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0)) as run, \
             patch.object(versions.time, "time", return_value=1000) as now:
            first = versions.catalog(True)
            self.assertEqual(run.call_count, 1)
            self.assertEqual(run.call_args.kwargs["timeout"], versions.APK_UPDATE_TIMEOUT)
            now.return_value += versions.APK_INDEX_TTL - 1
            warm = versions.catalog(True)
            self.assertEqual(run.call_count, 1)
            self.assertEqual(first["apk_index"], warm["apk_index"])
            self.assertEqual(packages.call_count, 3)
            now.return_value += 1
            versions.catalog(True)
            self.assertEqual(run.call_count, 2)
            signature.return_value = "other"
            versions.catalog(True)
            self.assertEqual(run.call_count, 3)
            now.return_value -= 5
            versions.catalog(True)
            self.assertEqual(run.call_count, 4)

    def test_alpine_timeout_is_visible_and_retried_on_the_next_check(self):
        ok = subprocess.CompletedProcess([], 0)
        timeout = subprocess.TimeoutExpired(["apk", "update"], versions.APK_UPDATE_TIMEOUT)
        with patch.object(versions, "github_versions", return_value=([], None)), \
             patch.object(components, "package_versions", return_value={"openvpn": ["2.7.10-r0"]}), \
             patch.object(versions, "apk_index_signature", return_value="one"), \
             patch.object(subprocess, "run", side_effect=[ok, timeout, ok]) as run, \
             patch.object(versions.time, "time", return_value=1000) as now:
            first = versions.catalog(True)
            now.return_value += versions.APK_INDEX_TTL + 1
            failed = versions.catalog(True)
            self.assertIn("alpine", failed["errors"])
            self.assertEqual(failed["items"]["openvpn"], first["items"]["openvpn"])
            self.assertEqual(failed["stale"]["openvpn"], first["checked_at"])
            self.assertNotIn("apk_index", failed)
            next_check = versions.catalog(True)
            self.assertEqual(run.call_count, 3)
            self.assertFalse(next_check["errors"])
            self.assertFalse(next_check["stale"])

    def test_large_release_is_streamed_across_bounded_reads(self):
        objects = [{"tag_name": "v1", "body": "Ж" * 180000}, {"tag_name": "v2"}]
        raw = json.dumps(objects, ensure_ascii=False).encode()
        stream = BytesIO(raw)
        with patch.object(stream, "read", wraps=stream.read) as read:
            self.assertEqual(list(versions.releases(stream)), objects)
            self.assertEqual(read.call_count, 2)
            self.assertEqual(read.call_args.args[0], 256 * 1024)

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

    def test_release_cache_hints_are_bounded_and_optional(self):
        body = b'sing-box' * 4096
        with patch.object(versions,'CACHE_BATCH',4096), \
             patch.object(versions.os,'POSIX_FADV_DONTNEED',4,create=True), \
             patch.object(versions.os,'posix_fadvise',create=True,side_effect=OSError) as advise:
            self.assertEqual(self.download('sing-box',self.tar_archive([('sing-box',body)])),body)
            self.assertGreaterEqual(advise.call_count,3)

    def test_only_a_verified_temporary_binary_can_be_moved(self):
        import component_binary, sing_box_update
        target=self.cache.parent/'sing-box'
        source=self.cache.parent/'candidate'
        source.write_bytes(b'validated')
        with patch.object(sing_box_update,'BINARY',target), \
             patch.object(sing_box_update,'CONFIG',self.cache.parent/'none.json'), \
             patch.object(component_binary,'run',return_value='sing-box version 1.0'), \
             patch.object(component_binary.subprocess,'run',return_value=subprocess.CompletedProcess([],1)), \
             patch.object(component_binary,'replace',side_effect=lambda f,d:Path(f).replace(d)):
            component_binary.install_binary('sing-box',source,'1.0')
            self.assertTrue(source.is_file())
            with self.assertRaises(ValueError):
                component_binary.install_binary('sing-box',source,'2.0',temporary=True)
            self.assertTrue(source.is_file())
            with patch.object(component_binary.shutil,'copy2',side_effect=AssertionError):
                component_binary.install_binary('sing-box',source,'1.0',temporary=True)
            self.assertFalse(source.exists())
            self.assertEqual(target.read_bytes(),b'validated')

    def test_installed_query_does_not_read_repositories_and_recovers_from_timeout(self):
        db=self.cache.parent/'installed'
        db.write_text('P:python3\nV:3.14.10-r1\n\nP:other\nV:1.0\n')
        with patch.object(components,'APK_DATABASE',db), \
             patch.object(subprocess,'run',side_effect=subprocess.TimeoutExpired('apk',2)) as run:
            self.assertEqual(components.package_versions(installed=True),{'python3':['3.14.10-r1']})
            self.assertIn('--no-network',run.call_args.args[0])
            self.assertIn('--repositories-file',run.call_args.args[0])
            with self.assertRaises(ValueError):
                components.package_versions(installed=False)

    def test_native_version_invalidates_on_replacement_and_retries_after_timeout(self):
        binary=self.cache.parent/'sing-box'
        binary.write_bytes(b'old')
        with patch.object(components,'run',side_effect=['old',subprocess.TimeoutExpired('version',3),'new']) as probe:
            self.assertEqual(components.native_version(binary),'old')
            self.assertEqual(components.native_version(binary),'old')
            binary.write_bytes(b'new release')
            self.assertEqual(components.native_version(binary),'')
            self.assertEqual(components.native_version(binary),'new')
            self.assertEqual(probe.call_count,3)

    def test_disk_scan_and_version_timeouts_keep_component_table_available(self):
        with patch.object(components,'package_versions',return_value={'python3':['3.14.10-r1']}), \
             patch.object(components,'native_version',return_value=''), \
             patch.object(components,'used_bytes',side_effect=subprocess.TimeoutExpired('du',3)), \
             patch.object(components.os,'uname',create=True) as uname, \
             patch.object(components.shutil,'disk_usage') as disk:
            uname.return_value.release='test'
            disk.return_value.free=10_000_000
            output=components.render()
            self.assertIn('components-table',output)
            self.assertIn('3.14.10-r1',output)

    def test_empty_available_list_does_not_replace_working_alpine_cache(self):
        with patch.object(versions,'github_versions',return_value=([],None)), \
             patch.object(components,'package_versions',side_effect=[{}, {'openvpn':['2.7']}, {}, {}]), \
             patch.object(subprocess,'run',return_value=subprocess.CompletedProcess([],0)):
            first=versions.catalog(True)
            second=versions.catalog(True)
        self.assertEqual(second['items']['openvpn'],first['items']['openvpn'])
        self.assertIn('alpine',second['errors'])
        self.assertIn('openvpn',second['stale'])
