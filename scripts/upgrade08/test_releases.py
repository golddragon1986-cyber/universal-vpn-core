"""Offline release checks. No request in this test suite is sent over the network."""
import hashlib
import io
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

if __package__:
    from . import releases
else:
    import releases


ROOT = Path(__file__).resolve().parents[2]


def fixture(version):
    for directory in (ROOT / "version" / version / "universal-vpn",
                      Path.cwd() / "output" / f"release-{version}"):
        if (directory / "SHA256SUMS").is_file():
            return directory
    raise FileNotFoundError(f"Missing test fixtures for {version}")


class Response(io.BytesIO):
    status = 200

    def geturl(self):
        return "https://release-assets.githubusercontent.com/test"


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        opener = patch.object(releases.urllib.request, "build_opener")
        self.network = opener.start()
        self.addCleanup(opener.stop)
        self.network.side_effect = AssertionError("Unexpected network access")
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.cache = Path(directory.name)
        for version in releases.PINS:
            dst = self.cache / f"release-{version}"
            dst.mkdir()
            for name in ("SHA256SUMS", "BUILD-INFO.json", *releases.SCRIPTS):
                shutil.copyfile(fixture(version) / name, dst / name)

    def test_pinned_metadata_and_offline_lookup(self):
        kits = releases.load(self.cache, offline=True)
        self.assertEqual(set(kits), {"0.77b", "0.8b"})
        for version, kit in kits.items():
            self.assertEqual(version, kit.version)
            self.assertEqual(set(kit.scripts), set(releases.SCRIPTS))
            for name, data in kit.scripts.items():
                self.assertEqual(hashlib.sha256(data).hexdigest(), kit.sums[name])
            for arch in ("armv7", "arm64"):
                for upx in (False, True):
                    name = kit.filename(arch, upx)
                    self.assertEqual(name, f"universal-vpn-core-{arch}{'-upx' if upx else ''}.tar")
                    self.assertEqual(kit.images[name]["sha256"], kit.sums[name])
                    with self.assertRaises(RuntimeError):
                        kit.archive(name)
        self.network.assert_not_called()

    def test_wrong_version_or_digest_never_overwritten(self):
        for name in ("SHA256SUMS", "BUILD-INFO.json", *releases.SCRIPTS):
            file = self.cache / "release-0.8b" / name
            original = file.read_bytes()
            altered = (self.cache / "release-0.77b" / name).read_bytes()
            file.write_bytes(altered)
            with self.assertRaisesRegex(RuntimeError, "SHA-256"):
                releases.load(self.cache)
            self.assertEqual(file.read_bytes(), altered)
            file.write_bytes(original)

    def test_no_arbitrary_paths(self):
        kit = releases.load(self.cache)["0.8b"]
        for name in ("../x.tar", "01-install.rsc", "universal-vpn-core-arm64.tar?fake", "D:\\bad.tar"):
            with self.assertRaises(RuntimeError):
                kit.archive(name)
        with self.assertRaises(RuntimeError):
            kit.filename("amd64", False)
        with self.assertRaises(RuntimeError):
            kit.filename("armv7", "plain")

    def test_only_verified_downloads_are_cached(self):
        path = self.cache / "release-0.8b" / "04-uninstall.rsc"
        good = path.read_bytes()
        path.unlink()
        self.network.side_effect = None
        send = self.network.return_value.open
        send.side_effect = [Response(b"not a script"), Response(good), Response(b"bad TAR")]
        with self.assertRaisesRegex(RuntimeError, "SHA-256"):
            releases.load(self.cache)
        self.assertFalse(path.exists())
        kit = releases.load(self.cache)["0.8b"]
        self.assertEqual(path.read_bytes(), good)
        self.assertEqual(send.call_args.args[0].full_url, releases._BASE + "/v0.8b/04-uninstall.rsc")
        self.assertEqual(send.call_count, 2)
        name = kit.filename("arm64", True)
        with self.assertRaisesRegex(RuntimeError, "SHA-256"):
            kit.archive(name)
        self.assertEqual(send.call_args.args[0].full_url, releases._BASE + "/v0.8b/" + name)
        self.assertFalse((path.parent / name).exists())

    def test_redirect_must_stay_on_github_https(self):
        redirect = releases._ReleaseRedirect()
        for url in ("http://github.com/x", "https://github.com.example/x",
                    "https://github.com@other.example/x", "https://127.0.0.1/x"):
            with self.assertRaises(RuntimeError):
                redirect.redirect_request(None, None, 302, "", {}, url)

    def test_local_tar_when_available(self):
        cache = Path.cwd() / "output"
        if not all((cache / f"release-{v}" / "SHA256SUMS").is_file() for v in releases.PINS):
            self.skipTest("Local release artifacts unavailable")
        found = 0
        for kit in releases.load(cache, offline=True).values():
            for name in kit.images:
                file = cache / f"release-{kit.version}" / name
                if file.exists():
                    self.assertEqual(kit.archive(name), file)
                    found += 1
        if not found:
            self.skipTest("Local TAR files unavailable")


if __name__ == "__main__":
    unittest.main()
