"""Offline contracts for the public RouterOS installer."""
import hashlib
import json
import unittest

if __package__:
    from . import dockerhub as hub
else:
    import dockerhub as hub

REPO = "golddragon86/universal-vpn-core"


class DockerHubTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.info = json.loads((hub.KIT / "BUILD-INFO.json").read_bytes())
        cls.data = hub.build(REPO)
        cls.script = cls.data.decode("ascii")

    def test_published_bytes(self):
        target = hub.PROJECT / "scripts/install-dockerhub.rsc"
        self.assertEqual(target.read_bytes(), self.data)
        self.assertLess(len(self.data), 60 * 1024)
        self.assertNotIn("\r", self.script)
        old = hub.PROJECT / "scripts/install-latest.rsc"
        self.assertEqual(old.read_bytes(), hub.render.render(self.info, hub.VERSION)["install-latest.rsc"])

    def test_all_platforms_and_both_variants(self):
        for arch in ("armv7", "arm64", "386", "amd64"):
            for extra in ("", "-upx"):
                item = self.info["images"][f"universal-vpn-core-{arch}{extra}.tar"]
                self.assertIn(f'"{hub.VERSION}-{arch}{extra}"="{item["image_id"]}"', self.script)
        self.assertIn(f':local image ("{REPO}:" . $hubTag)', self.script)
        self.assertNotIn(":latest", self.script)

    def test_no_archive_staging(self):
        for forbidden in ("releases/assets", "api.github.com", ".tar", "/disk add",
                          "/disk remove", "file=$image", "check-certificate=no"):
            self.assertNotIn(forbidden, self.script)
        self.assertIn("remote-image=$image check-certificate=yes", self.script)
        self.assertIn("start-on-boot=no", self.script)
        for name in hub.STEPS:
            raw = (hub.KIT / name).read_bytes()
            self.assertIn(hashlib.sha512(raw).hexdigest(), self.script)

    def test_registry_disk_reserve(self):
        baseline = {"armv7": 85, "arm64": 85, "386": 90, "amd64": 95}
        expected = {"armv7": (111, 68), "arm64": (112, 70), "386": (117, 71), "amd64": (123, 72)}
        for arch, pair in expected.items():
            for upx, suffix in enumerate(("", "-upx")):
                slug = arch + suffix
                size = self.info["images"][f"universal-vpn-core-{slug}.tar"]["bytes"]
                reserve = (size + 1048575) // 1048576
                self.assertIn(f'"{slug}"={reserve}', self.script)
                self.assertEqual((50 if upx else baseline[arch]) + reserve, pair[upx])
        self.assertIn("($hubLayerMiB->$plain)", self.script)
        self.assertIn("($hubLayerMiB->$packed)", self.script)

    def test_order_and_guards(self):
        seq = ["Clean installation only.", "Image [1-2", "Disk number [", "Invalid installation step",
               "/container add name=universal-vpn-core", "Unexpected OCI image ID",
               "/ip firewall nat add chain=dstnat", "Wrong container bindings", "Routing script changed",
               "/container set $instance start-on-boot=yes", "/container start $instance",
               "/import file-name=$enableFile"]
        pos = [self.script.index(text) for text in seq]
        self.assertEqual(pos, sorted(pos))
        self.assertEqual(self.script.count("$hubRestore changed=$hubTemporary"), 2)
        self.assertIn("A different registry is configured", self.script)
        self.assertIn("Empty registry URL with saved credentials", self.script)
        self.assertNotIn("/system device-mode update", self.script)

    def test_repository_is_data(self):
        for value in ("x", 'a/b";/system reboot', "aa/b:tag", "aa/b@sha256:a",
                      "aa//b", "foo/bar\n", "a.b/c", "https://hub.docker.com/abc/def"):
            with self.assertRaises(ValueError):
                hub.repository(value)

    def test_readme_commands(self):
        text = (hub.PROJECT / "README.md").read_text(encoding="utf-8")
        for script in ("install-dockerhub.rsc", "install-latest.rsc"):
            commands = [s for s in text.splitlines() if "/main/scripts/" + script in s]
            self.assertEqual(len(commands), 2)
            self.assertEqual(commands[0], commands[1])
            self.assertIn("check-certificate=yes", commands[0])


if __name__ == "__main__":
    unittest.main()
