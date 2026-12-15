"""Check the 0.75b RouterOS distribution without contacting a router or GitHub."""
import hashlib
from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[1]
RELEASE = ROOT / "version/0.75b/universal-vpn"
LOADER = (ROOT / "scripts/install-latest.rsc").read_text(encoding="utf-8")
SETUP = (RELEASE / "01-install.rsc").read_text(encoding="utf-8")


class UpxInstall(unittest.TestCase):
    def test_pinned_downloads_match_checkout(self):
        # RouterOS compares the exact byte count from raw.githubusercontent.com.
        size = int(re.search(r":set fileBytes (\d+)", LOADER)[1])
        self.assertEqual(size, len(SETUP.encode()))
        sha = hashlib.sha256(SETUP.encode()).hexdigest()
        setup_url = re.search(r':local upxInstaller "([^"]+)"', LOADER)[1]
        loader_url = re.search(r'/tool fetch url="([^"]+)"',
                                (ROOT / "scripts/install-from-github.rsc").read_text())[1]
        self.assertRegex(setup_url, r"/[0-9a-f]{40}/version/0\.75b/universal-vpn/01-install\.rsc$")
        self.assertRegex(loader_url, r"/[0-9a-f]{40}/scripts/install-latest\.rsc$")
        for doc in (ROOT / "README.md", RELEASE / "README.md", RELEASE / "CHANGELOG.md"):
            body = doc.read_text(encoding="utf-8")
            self.assertIn(sha, body)
            self.assertIn(setup_url, body)
            self.assertIn('uvpn075Package "upx"; /tool fetch url="' + loader_url + '"', body)

    def test_archive_and_storage_budgets(self):
        def thresholds(script, var):
            return [int(n) for n in re.findall(r":(?:local|set) " + var + r" (\d+)", script)]

        mib = 1024**2
        before = thresholds(LOADER, "required")
        after = thresholds(SETUP, "minimum")
        self.assertEqual(before[:2], [256*mib, 320*mib])
        self.assertEqual(after[:2], [160*mib, 192*mib])
        self.assertEqual(len(before), 4)
        scripts = sum(len(f.read_text(encoding="utf-8").encode()) for f in RELEASE.glob("0*.rsc"))
        sizes = thresholds(SETUP, "packedBytes")
        self.assertEqual(sizes, [27422720, 29388800])
        for i, cpu in enumerate(("armv7", "arm64")):
            with self.subTest(cpu=cpu):
                self.assertLessEqual(before[i+2], 90 * mib)
                self.assertGreater(before[i+2] - scripts, after[i+2])
                self.assertLess(sizes[i], 48 * 1000**2)
                self.assertRegex(SETUP, rf'core-{cpu}-upx\.tar"="[a-f0-9]{{64}}"')

    def test_temp_disk_lifetime(self):
        self.assertIn('type=tmpfs slot=$ramSlot', LOADER)
        self.assertIn('type="tmpfs" and mount-point=$ramSlot', SETUP)
        self.assertIn('[:pick $found 0] != $owned', LOADER)
        self.assertLess(LOADER.index('and extracting=yes', LOADER.index(':local releaseRam')),
                        LOADER.index('/disk remove $owned'))
        self.assertLess(LOADER.index('dst-path=$archive'), LOADER.index('/import file-name='))
        self.assertLess(LOADER.index('/import file-name='), LOADER.index('$releaseRam owned='))
        self.assertLess(LOADER.rindex('$releaseRam owned='), LOADER.index('/container start $instance'))
        self.assertIn(':set image $staged', SETUP)
        self.assertIn(':local root ($base . "/rootfs")', SETUP)
        self.assertIn(':local data ($base . "/data")', SETUP)
        self.assertLess(SETUP.index('image-id] != $digest'), SETUP.index('start-on-boot=yes'))


if __name__ == "__main__":
    unittest.main()
