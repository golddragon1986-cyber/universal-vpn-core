"""Synthetic, non-executed ELF fixtures for the offline update helper."""
import hashlib
import os
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

from stage_update import check_binary, MARKERS, stage


def image(component="panel", machine=183, second=0, tag=0):
    data = bytearray(256)
    data[:7] = b"\x7fELF\x02\x01\x01"
    struct.pack_into("<HHIQQ", data, 16, 3, machine, 1, 0x10A0, 64)
    struct.pack_into("<HHH", data, 52, 64, 56, 2)
    struct.pack_into("<IIQQQQQ", data, 64, 1, 5, 0, 0x1000, 0, 256, 256)
    struct.pack_into("<IIQQQQQ", data, 120, second, 0, 176, 0, 0, 32, 32)
    struct.pack_into("<Q", data, 176, tag)
    data[208:208 + len(MARKERS[component])] = MARKERS[component]
    return bytes(data)


class StageTests(unittest.TestCase):
    def test_exact_file_pair_and_no_overwrite(self):
        for name in MARKERS:
            with self.subTest(name=name), tempfile.TemporaryDirectory() as work:
                source, output = Path(work) / "binary", Path(work) / "ready"
                source.write_bytes(image(name))
                digest = hashlib.sha256(source.read_bytes()).hexdigest()
                self.assertEqual(stage(name, source, digest.upper(), output), digest)
                binary, checksum = output / (name + ".next"), output / (name + ".next.sha256")
                self.assertEqual(set(output.iterdir()), {binary, checksum})
                self.assertEqual(binary.read_bytes(), source.read_bytes())
                self.assertEqual(checksum.read_bytes(), digest.encode("ascii"))
                if os.name == "posix":
                    self.assertEqual(binary.stat().st_mode & 0o777, 0o755)
                    self.assertEqual(checksum.stat().st_mode & 0o777, 0o600)
                with self.assertRaises(FileExistsError):
                    stage(name, source, digest, output)

    def test_rejects_bad_hash_without_writing(self):
        with tempfile.TemporaryDirectory() as work:
            source, output = Path(work) / "binary", Path(work) / "ready"
            source.write_bytes(image())
            for expected in ["0" * 64, "invalid", "0" * 64 + "\n"]:
                with self.assertRaises(ValueError):
                    stage("panel", source, expected, output)
                self.assertFalse(output.exists())

    def test_pack_only_verified_panel_and_hash_the_staged_bytes(self):
        from build import oci
        with tempfile.TemporaryDirectory() as work, patch.dict(oci) as tools:
            source, output = Path(work) / "binary", Path(work) / "ready"
            raw = image()
            packed = raw[:100] + b"UPX!"
            source.write_bytes(raw)
            with patch.dict(tools, pack_core=lambda *a, **k: self.fail("unverified input")):
                for data in [raw, raw + b"UPX!", image("mihomo")]:
                    source.write_bytes(data)
                    digest = "0" * 64 if data == raw else hashlib.sha256(data).hexdigest()
                    with self.assertRaises(ValueError):
                        stage("panel", source, digest, output, upx="upx")
                    self.assertFalse(output.exists())
            source.write_bytes(raw)
            tools["pack_core"] = lambda *a, **k: (packed, "test")
            digest = stage("panel", source, hashlib.sha256(raw).hexdigest(), output, upx="upx")
            self.assertEqual((output / "panel.next").read_bytes(), packed)
            self.assertEqual(digest, hashlib.sha256(packed).hexdigest())
            self.assertEqual((output / "panel.next.sha256").read_bytes(), digest.encode("ascii"))

    def test_armv7_header_and_dependencies_are_arch_specific(self):
        def arm32(second=0, tag=0):
            data = bytearray(image())
            data[4] = 1
            struct.pack_into("<HHIIIIIHHH", data, 16, 2, 40, 1, 0x10A0, 52, 0, 0x05000400, 52, 32, 2)
            struct.pack_into("<8I", data, 52, 1, 0, 0x1000, 0, 256, 256, 5, 0x1000)
            struct.pack_into("<8I", data, 84, second, 176, 0, 0, 16, 16, 0, 0)
            struct.pack_into("<4I", data, 176, tag, 0, 0, 0)
            return bytes(data)
        check_binary("panel", arm32(), "armv7")
        check_binary("panel", arm32(2, 7), "armv7")
        with self.assertRaises(ValueError):
            check_binary("panel", arm32())
        for bad in (image(), arm32(3), arm32(2, 1), arm32()[:-1], arm32() + b"UPX!"):
            with self.assertRaises(ValueError):
                check_binary("panel", bad, "armv7")

    def test_binary_constraints_and_marker(self):
        check_binary("panel", image(second=2, tag=7))
        for bad in (image("mihomo"), image(machine=62), image(second=3),
                    image(second=2, tag=1), image()[:-1], image() + b"UPX!"):
            with self.assertRaises(ValueError):
                check_binary("panel", bad)


if __name__ == "__main__":
    unittest.main()
