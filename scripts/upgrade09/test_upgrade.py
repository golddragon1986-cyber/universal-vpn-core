"""Offline installer and migration contract. Run with python scripts/upgrade09/test_upgrade.py."""
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest
import zipfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "experiments/ax3-lab"))
from build_release_09 import finish, upgrade
from veth import render as installer


class Upgrade(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        self.info = {
            "version": "0.9b",
            "component_abi": "UVPNC-AX3-SUPERVISOR-1+REDIRECT-1",
            "component_updates": False,
            "upgrade_from": "0.83b",
            "images": {},
        }
        original = ROOT / "version/0.83b/universal-vpn/BUILD-INFO.json"
        for name, old in json.loads(original.read_text())["images"].items():
            data = name.encode()
            (self.folder / name).write_bytes(data)
            self.info["images"][name] = {
                "version": "0.9b-upx" if "-upx" in name else "0.9b",
                "platform": old["platform"],
                "source_image_id": old["image_id"],
                "base_sha256": old["sha256"],
                "image_id": hashlib.sha256(b"id" + data).hexdigest(),
                "sha256": hashlib.sha256(data).hexdigest(),
                "bytes": len(data),
                "tcp_ingress": "redirect-legacy" if "armv7" in name else "redirect",
            }
        self.write()

    def write(self):
        (self.folder / "BUILD-INFO.json").write_text(json.dumps(self.info))

    def test_release(self):
        finish(self.folder)
        scripts = {f.name: f.read_bytes() for f in self.folder.glob("*.rsc")}
        self.assertEqual(len(scripts), 10)
        with zipfile.ZipFile(self.folder / "upgrade-083-to-09.zip") as archive:
            self.assertIsNone(archive.testzip())
            self.assertEqual({name for name in archive.namelist() if name.endswith(".rsc")},
                             {file + ".rsc" for _, file in upgrade.ACTIONS})
            for name in archive.namelist():
                self.assertEqual(archive.read(name), (self.folder / name).read_bytes())
        loader = scripts.pop("install-latest.rsc")
        self.assertIn(b':local tag "v0.9b"', loader)
        self.assertIn(b'/v0.9b/version/0.9b/universal-vpn/', loader)
        self.assertNotIn(b'uvpn083', loader)
        self.assertNotIn(b'0.83b', loader)
        self.assertIn(b'uvpn09ram', loader)
        for key in ("01-install.rsc", "04-uninstall.rsc"):
            self.assertIn(hashlib.sha512(scripts[key]).hexdigest().encode(), loader)
        for key in ("02-enable-routing.rsc", "03-disable-routing.rsc"):
            self.assertIn(hashlib.sha256(scripts[key]).hexdigest().encode(), loader)
        for name, script in scripts.items():
            self.assertNotIn(b"\r", script)
            self.assertLess(len(script), 60 * 1024)
            self.assertNotIn(b"uv09-lab", script)
            self.assertNotIn(b"raw.githubusercontent.com", script)
            self.assertNotIn(b"python", script.lower())
            self.assertNotRegex(script, b"@[A-Z]+@")
        setup = scripts["01-install.rsc"]
        self.assertIn(hashlib.sha512(scripts["04-uninstall.rsc"]).hexdigest().encode(), setup)
        self.assertIn(b"uvpn09ram", setup)
        self.assertNotIn(b"uvpn083ram", setup)
        self.assertNotIn(b"0.83b", setup)
        for name, row in self.info["images"].items():
            self.assertIn(row["sha256"].encode(), loader)
            self.assertIn(row["image_id"].encode(), setup)
            mem = installer.ram_bytes(installer.PEAK_KIB[name])
            pair = '"{}"={{"archive"="{}";"target"="{}";"bytes"={};"engine"="{}";"space"={};"memory"={}}}'.format(
                row["source_image_id"], name, row["image_id"], row["bytes"], row["tcp_ingress"],
                (50 if "-upx" in name else 100) * 1024**2, mem)
            self.assertIn(pair.encode(), scripts["upgrade-083.rsc"])
        sums = (self.folder / "SHA256SUMS").read_text().splitlines()
        self.assertEqual(len(sums), len(list(self.folder.iterdir())) - 1)
        for line in sums:
            digest, name = line.split("  ")
            self.assertEqual(digest, hashlib.sha256((self.folder / name).read_bytes()).hexdigest())

    def test_order_and_exclusive_mounts(self):
        apply = upgrade.render(self.folder, "apply").decode()
        rehearsal = upgrade.render(self.folder, "rehearse").decode()
        self.assertEqual(apply.replace(':local action "apply"', ':local action "rehearse"'), rehearsal)
        steps = ['phase="staging"', 'dst="/mnt/uvpnc-from-083" mode=ro', 'image-id=$wanted and stopped=yes',
                 '/disk remove $ramId', 'phase="copy"', '/container stop $oldId', '/container start $newId',
                 'size=77', 'phase="trial"', '/container mounts set $binding src=$dstPath',
                 'Failed trial health checks', 'Rehearsal failure requested', 'phase="commit"',
                 'native-accept-083', 'Commit not confirmed', 'phase="done"', 'refused second writer',
                 '/container mounts set $binding src=$srcPath', '/container start $oldId', 'phase="restored"']
        positions = [apply.index(s) for s in steps]
        self.assertEqual(positions, sorted(positions))
        for unsafe in ('/file remove ', '/container remove ', '/system scheduler', 'privileged=yes'):
            self.assertNotIn(unsafe, apply)

    def test_isolation_and_recovery(self):
        for action in ("apply", "prepare", "rehearse", "recover", "discard"):
            script = upgrade.render(self.folder, action, lab=True)
            self.assertIn(b'"uv09-lab"', script)
            self.assertNotIn(b'"universal-vpn-core"', script)
            self.assertNotIn(b'"uvpn-main-veth"', script)
        recover = upgrade.render(self.folder, "recover").decode()
        self.assertIn("^(copy|trial|commit)", recover)
        self.assertNotIn("/file remove ", recover)
        discard = upgrade.render(self.folder, "discard").decode()
        for guard in ("DISCARD-FAILED-09", ",yes,restored", ",no,restored", "Trial directories used elsewhere"):
            self.assertLess(discard.index(guard), discard.index("/container remove $bad"))

    def test_reject_changed_tar_and_metadata(self):
        first, second, *_ = self.info["images"].values()
        for key, invalid in (("source_image_id", "1"*64), ("base_sha256", "2"*64),
                             ("image_id", second["image_id"]), ("platform", "linux/amd64"),
                             ("tcp_ingress", "unsupported"), ("version", "0.83b")):
            with self.subTest(key=key):
                good, first[key] = first[key], invalid
                self.write()
                with self.assertRaises(ValueError):
                    upgrade.render(self.folder, "apply")
                first[key] = good
        self.write()
        first_tar = next(self.folder.glob("*.tar"))
        first_tar.write_bytes(b"x" * first_tar.stat().st_size)
        with self.assertRaises(ValueError):
            upgrade.render(self.folder, "prepare")


if __name__ == "__main__":
    unittest.main()
