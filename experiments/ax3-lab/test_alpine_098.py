import os
from pathlib import Path
import tempfile
import unittest

from alpine_098 import ARCH, PINS, capture, inventory, load_bases
from build_release_092 import CORE_PREDECESSOR


class AlpineBaseline(unittest.TestCase):
    def test_platform_contract(self):
        self.assertEqual(CORE_PREDECESSOR["0.98b"], "0.971b")
        self.assertEqual(set(PINS), set(ARCH))
        for arch, pin in PINS.items():
            self.assertEqual(pin["apk_arch"], ARCH[arch])
            packages = pin["installed"]
            self.assertEqual(packages["musl"], packages["musl-utils"])
            self.assertEqual(packages["busybox"], packages["busybox-binsh"])
            self.assertEqual(packages["busybox"], packages["ssl_client"])
            self.assertEqual(packages["apk-tools"], packages["libapk"])
            self.assertEqual("iptables-legacy" in packages, arch != "armv7")
            self.assertEqual(len(pin["upgraded"]), 7 if arch.startswith("arm") else 2)
            self.assertTrue(all(path.startswith(("lib/ld-musl-", "lib/apk/db/")) or path in
                                ("bin/busybox", "sbin/apk", "usr/lib/libapk.so.3.0.0")
                                for path in pin["old_files"]))

    def test_reject_duplicates_or_changed_archive(self):
        with self.assertRaises(ValueError):
            inventory(b"P:musl\nV:1\n\nP:musl\nV:2\n")
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work) / "alpine-0.98b"
            folder.mkdir()
            for cpu in ARCH:
                (folder / (cpu + ".tar.gz")).write_bytes(b"corrupt")
            with self.assertRaisesRegex(ValueError, "SHA-256"):
                load_bases(Path(work))

    @unittest.skipUnless(os.getenv("UVPNC_ALPINE_INPUTS"), "Requires signed-package build inputs")
    def test_recapture_all_four_archives(self):
        inputs = Path(os.environ["UVPNC_ALPINE_INPUTS"])
        patches, versions = load_bases(inputs)
        self.assertEqual(len(versions), 7)
        with tempfile.TemporaryDirectory() as work:
            for cpu, changes in patches.items():
                root = Path(work) / cpu
                (root / "etc/apk").mkdir(parents=True)
                (root / "etc/apk/arch").write_text(ARCH[cpu])
                for name, (_, body) in changes.items():
                    dest = root / name
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    dest.write_bytes(body)
                capture(cpu, root, Path(work))
            self.assertEqual(load_bases(Path(work)), (patches, versions))
