"""Offline contracts for the public RouterOS installer."""
import hashlib
import json
from pathlib import Path
import tempfile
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

    def test_guarded_hub_pins_same_steps_with_preflight_and_size_limit(self):
        info = dict(self.info, routeros_guard=True)
        scripts = hub.render.render(info, info["version"])
        with tempfile.TemporaryDirectory() as folder:
            kit = Path(folder)
            (kit / "BUILD-INFO.json").write_text(json.dumps(info), encoding="utf-8")
            for name in (*hub.STEPS, "05-profile.rsc"):
                (kit / name).write_bytes(scripts[name])
            data = hub.build(REPO, kit)
        self.assertLess(len(data), 60 * 1024)
        script = data.decode("ascii")
        self.assertNotIn("/ip dns set", script)
        self.assertNotIn("/tool netwatch add", script)
        seq = ["Existing UvpnC guard", "get allow-remote-requests", "real IPv4 answer for example.org",
               "Invalid installation step", "/file add name=$base", "/container start $instance",
               "/import file-name=$enableFile"]
        pos = [script.index(token) for token in seq]
        self.assertEqual(pos, sorted(pos))
        for name in (*hub.STEPS, "05-profile.rsc"):
            self.assertIn(f'"{name}"={len(scripts[name])}', script)
            self.assertIn(hashlib.sha512(scripts[name]).hexdigest(), script)

    def test_all_platforms_and_both_variants(self):
        for arch in ("armv7", "arm64", "386", "amd64"):
            for extra in ("", "-upx"):
                item = self.info["images"][f"universal-vpn-core-{arch}{extra}.tar"]
                registry = hub.registry_row(item)
                self.assertIn(f'"{hub.VERSION}-{arch}{extra}"="{registry["image_id"]}"', self.script)
                self.assertNotEqual(item["image_id"], registry["image_id"])
                self.assertNotIn(item["image_id"], self.script)
        self.assertIn(f':local image ("{REPO}:" . $hubTag)', self.script)
        self.assertNotIn(":latest", self.script)

    def test_no_archive_staging(self):
        for forbidden in ("releases/assets", "api.github.com", ".tar", "file=$image", "check-certificate=no"):
            self.assertNotIn(forbidden, self.script)
        self.assertIn("remote-image=$image check-certificate=yes", self.script)
        self.assertIn("start-on-boot=no", self.script)
        for name in (*hub.STEPS, "05-profile.rsc"):
            raw = (hub.KIT / name).read_bytes()
            self.assertIn(hashlib.sha512(raw).hexdigest(), self.script)

    def test_ram_disk_is_temporary_and_owned(self):
        for line in hub.render.read("disk-limits.rsc").splitlines():
            self.assertIn(line, self.script)
        self.assertIn("tmpfs-max-size=67108864 smb-sharing=no media-sharing=no", self.script)
        self.assertIn("[:pick $found 0] != $owned", self.script)
        slot = "uvpn" + hub.render.short_version(hub.VERSION) + "hub"
        self.assertIn(f"Existing tmpdir points to {slot}", self.script)
        self.assertIn("/container config set tmpdir=$prior", self.script)
        self.assertIn("/disk remove $owned", self.script)
        self.assertNotIn("$hubLayerMiB", self.script)
        self.assertLess(self.script.index(f"/container config set tmpdir={slot}"),
                        self.script.index("/container add name=($pf->0)"))
        self.assertLess(self.script.index("$hubRestore changed=$hubTemporary"),
                        self.script.index("/container start $instance"))

    def test_order_and_guards(self):
        seq = ["Clean installation only.", "Image [1-2", "Disk number [", "Invalid installation step",
               "/container add name=($pf->0)", "Unexpected OCI image ID",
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

    def test_registry_default_committed_only_after_verified_install(self):
        setup = hub.render.render(self.info, hub.VERSION)["01-install.rsc"].decode()
        for script, success in ((setup, "/container set $instance start-on-boot=yes"),
                                (self.script, "/import file-name=$enableFile")):
            after = script.split(success, 1)[1]
            write = '/container config set registry-url="https://registry-1.docker.io"'
            self.assertEqual(after.count(write), 1)
            self.assertGreaterEqual(after.count("get registry-url"), 2)
            self.assertIn('[:typeof $field]="str" && [:len $field]=0', after)
            self.assertLess(after.index('[$uvRegEmpty "username"] && [$uvRegEmpty "password"]'),
                            after.index(write))
            self.assertNotIn('registry-url=""', after)
            self.assertNotRegex(script, r"/container config set [^\n]*(username|password)=")
        self.assertIn("uvRegEmpty", hub.render.read("registry-default.rsc"))
        self.assertNotIn("uvRegEmpty", (hub.PROJECT / "version/0.97b/universal-vpn/01-install.rsc").read_text())

    def test_readme_commands(self):
        text = (hub.PROJECT / "README.md").read_text(encoding="utf-8")
        for script in ("install-dockerhub.rsc", "install-latest.rsc"):
            commands = [s for s in text.splitlines() if "/main/scripts/" + script in s]
            self.assertEqual(len(commands), 2)
            self.assertEqual(commands[0], commands[1])
            self.assertIn("check-certificate=yes", commands[0])


if __name__ == "__main__":
    unittest.main()
