"""Offline cross-checks for the published 0.83b kit and its GitHub entry points."""

import hashlib
import importlib.util
import json
from pathlib import Path
import re
import unittest


ROOT = Path(__file__).resolve().parents[1]
VERSION = "0.83b"
TAG = "v" + VERSION
KIT = ROOT / "version" / VERSION / "universal-vpn"
VETH = ROOT / "experiments/ax3-lab/veth"
REPO = "golddragon1986-cyber/universal-vpn-core"
RELEASES = f"https://github.com/{REPO}/releases"
BOOTSTRAP = f"https://raw.githubusercontent.com/{REPO}/{TAG}/scripts/install-latest.rsc"
SCRIPTS = ("01-install.rsc", "02-enable-routing.rsc", "03-disable-routing.rsc", "04-uninstall.rsc")
PLATFORMS = {"armv7": "linux/arm/v7", "arm64": "linux/arm64"}
TARS = {f"universal-vpn-core-{arch}{suffix}.tar": (platform, VERSION + suffix)
        for arch, platform in PLATFORMS.items() for suffix in ("", "-upx")}
MIB = 1024**2


def read(path):
    return path.read_text(encoding="utf-8")


class Installer083(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.info = json.loads(read(KIT / "BUILD-INFO.json"))
        cls.loader = read(KIT / "install-latest.rsc")
        cls.setup = read(KIT / SCRIPTS[0])

    def test_release_manifest(self):
        # The repository stores text assets. TARs and licenses are also checked
        # byte for byte when running against a complete release directory.
        files = {*SCRIPTS, "install-latest.rsc", "BUILD-INFO.json", "README.md", "CHANGELOG.md", "prepare-components-083.rsc"}
        assets = files | set(TARS) | {"LICENSE.mihomo", "LICENSE.zstd", "mihomo-v1.19.35-uvpnc-source.tar.gz"}
        sums = {}
        for line in read(KIT / "SHA256SUMS").splitlines():
            self.assertRegex(line, r"^[0-9a-f]{64}  [A-Za-z0-9._-]+$")
            digest, name = line.split("  ")
            self.assertNotIn(name, sums)
            sums[name] = digest
        self.assertEqual(set(sums), assets)
        self.assertEqual({p.name for p in KIT.glob("*.rsc")}, {*SCRIPTS, "install-latest.rsc", "prepare-components-083.rsc"})
        for name in assets:
            path = KIT / name
            if name in files or path.exists():
                self.assertEqual(hashlib.sha256(path.read_bytes()).hexdigest(), sums[name], name)
        self.assertEqual(self.info["version"], VERSION)
        self.assertRegex(self.info["source_commit"], r"^[0-9a-f]{40}$")
        self.assertIs(self.info["clean_install_required"], False)
        self.assertEqual(self.info["arm64_page_kib"], 4)
        self.assertEqual(set(self.info["images"]), set(TARS))
        for name, (platform, version) in TARS.items():
            row = self.info["images"][name]
            with self.subTest(archive=name):
                self.assertEqual((row["platform"], row["version"]), (platform, version))
                self.assertEqual(row["sha256"], sums[name])
                self.assertRegex(row["image_id"], r"^[0-9a-f]{64}$")
                self.assertGreater(row["bytes"], 0)
                if (KIT / name).exists():
                    self.assertEqual((KIT / name).stat().st_size, row["bytes"])
                self.assertIn(f'"{name}"="{row["image_id"]}"', self.setup)
                self.assertIn(f'"{name}"={row["bytes"]}', self.setup)
        for name in (*SCRIPTS, *TARS):
            size = self.info["images"][name]["bytes"] if name in TARS else (KIT / name).stat().st_size
            self.assertIn(f'"{name}"="sha256:{sums[name]}"', self.loader)
            self.assertIn(f'"{name}"={size}', self.loader)

    def test_paired_cores_and_panels(self):
        previous = json.loads(read(ROOT / "version/0.82b/universal-vpn/BUILD-INFO.json"))
        for arch in PLATFORMS:
            plain = f"universal-vpn-core-{arch}.tar"
            packed = f"universal-vpn-core-{arch}-upx.tar"
            for binary in ("core", "panel"):
                field = binary + "_sha256"
                current = self.info["images"][plain][field]
                self.assertEqual(self.info["images"][packed][field], current)
                self.assertEqual(previous["images"][plain][field] == current, binary == "core")
                self.assertNotEqual(self.info["images"][packed]["packed_" + field], current)
        self.assertIn("patches/mihomo-diagnostics.patch", self.info["core_patches"])
        self.assertFalse(self.info["additional_clients"])

    def test_pinned_panel_upgrade(self):
        old = json.loads(read(ROOT / "version/0.8b/universal-vpn/BUILD-INFO.json"))
        latest = json.loads(read(ROOT / "version/0.82b/universal-vpn/BUILD-INFO.json"))
        prior = json.loads(read(ROOT / "version/0.81b/universal-vpn/BUILD-INFO.json"))
        base = json.loads(read(ROOT / "version/0.77b/universal-vpn/BUILD-INFO.json"))
        name = "prepare-components-083.rsc"
        prepare = read(KIT / name)
        self.assertEqual(prepare, read(ROOT / "scripts" / name))
        self.assertLess(len(prepare.encode()), 65535)
        self.assertNotIn("#@", prepare)
        self.assertNotIn("/container stop", prepare)
        self.assertNotIn("mv ", prepare)
        self.assertIn(f"/download/{TAG}/", prepare)
        self.assertEqual(self.info["component_abi"], "UVPNC-AX3-SUPERVISOR-1")
        self.assertTrue(self.info["component_updates"])
        self.assertEqual(self.info["panel_upgrade_from"], "0.8b")
        for tar, row in self.info["images"].items():
            prev = old["images"][tar]
            prefix = "packed_" if "-upx" in tar else ""
            for origin in [prev, prior["images"][tar], latest["images"][tar], base["images"][tar]]:
                pin = f':if ($current="{origin["image_id"]}")'
                line, = [l for l in prepare.splitlines() if l.startswith(pin)]
                args = line.split('params "')[1].split('"')[0].split()
                self.assertEqual(args[:7], [tar, str(row["bytes"]), row["sha256"], row["layer_sha256"],
                                            prev[prefix+"core_sha256"], prev[prefix+"panel_sha256"],
                                            row[prefix+"panel_sha256"]])
                self.assertGreater(int(args[7]) * 1024, row["sizes"]["panel"])
                self.assertEqual(len(args), 10)
                self.assertEqual(args[9], latest["images"][tar][prefix+"panel_sha256"])
                self.assertEqual(row[prefix+"core_sha256"], latest["images"][tar][prefix+"core_sha256"])
                self.assertNotEqual(row[prefix+"panel_sha256"], latest["images"][tar][prefix+"panel_sha256"])
                self.assertEqual(args[8], prior["images"][tar][prefix+"panel_sha256"])
                self.assertEqual(row[prefix+"core_sha256"],prior["images"][tar][prefix+"core_sha256"])
                self.assertEqual(row[prefix+"core_sha256"],prev[prefix+"core_sha256"])
                self.assertNotEqual(row[prefix+"panel_sha256"],prev[prefix+"panel_sha256"])

    def test_generated_assets(self):
        spec = importlib.util.spec_from_file_location("installer_083_renderer", VETH / "render.py")
        renderer = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(renderer)
        generated = renderer.render(self.info)
        self.assertEqual(set(generated), {*SCRIPTS, "install-latest.rsc"})
        for name, payload in generated.items():
            self.assertLess(len(payload), 65535)
            if name in ("install-latest.rsc", "01-install.rsc", "04-uninstall.rsc"):
                self.assertEqual((ROOT / "scripts" / name).read_bytes(), payload, name)
            else:
                self.assertEqual((KIT / name).read_bytes(), payload, name)
            self.assertNotRegex(payload, rb'0\.7[67]b|veth1|uvpn(?:Remove)?07[67]|uvpnVethPackage|uvpnRemoveVeth|#@')
            if name in SCRIPTS:
                self.assertIn(b"uvpnc-0.83b", payload)
        self.assertIn(b':global uvpnRemove083', generated[SCRIPTS[-1]])
        self.assertIn(b'"DELETE-0.83b"', generated[SCRIPTS[-1]])
        self.assertEqual((ROOT / "scripts/install-latest.rsc").read_bytes(), generated["install-latest.rsc"])

    def test_ram_loader_and_published_release_are_compatible(self):
        menu = read(ROOT / "scripts/install-latest.rsc")
        self.assertIn(f':local tag "{TAG}"',menu)
        for name in ("01-install.rsc", "04-uninstall.rsc"):
            step = (ROOT / "scripts" / name).read_bytes()
            self.assertIn(f'"{name}"="{hashlib.sha512(step).hexdigest()}"',menu)
            self.assertIn(f'"{name}"={len(step)}',menu)
        for asset in (*SCRIPTS[1:3],*TARS):
            for match in re.findall(r'"'+re.escape(asset)+r'"=(?:"sha256:[a-f0-9]{64}"|[0-9]+)',self.loader):
                self.assertIn(match,menu)

    def test_github_entry_points(self):
        wrapper = read(ROOT / "scripts/install-from-github.rsc")
        command, = [line for line in wrapper.splitlines() if "/tool fetch" in line]
        self.assertRegex(command, r'url="https://raw\.githubusercontent\.com/' + REPO + r'/[a-f0-9]{40}/scripts/install-latest\.rsc"')
        self.assertNotIn("uvpn083Package", command)
        for doc, count in [(ROOT / "README.md", 2), (VETH / "README.md", 1)]:
            text = read(doc)
            self.assertEqual(text.count(command), count)
            self.assertNotIn(BOOTSTRAP, text)
            self.assertNotRegex(text, r"uvpn07[67]Package|uvpn-install-07[67]\.rsc|uvpnVethPackage")
        self.assertIn(f"{RELEASES}/tag/{TAG}", read(ROOT / "README.md"))
        self.assertIn('dst-path="uvpn-menu-083.rsc"', wrapper)
        self.assertIn('check-certificate=yes', wrapper)
        self.assertLess(wrapper.index("/tool fetch"), wrapper.index('/import file-name="uvpn-menu-083.rsc"'))

    def test_published_entry_points(self):
        text = read(KIT / "README.md")
        self.assertIn(f"{RELEASES}/tag/{TAG}", text)
        for variant in ("plain", "upx"):
            selection = f'uvpn083Package "{variant}"'
            commands = [line for line in text.splitlines() if selection in line and "/tool fetch" in line]
            self.assertTrue(commands, selection)
            for line in commands:
                self.assertIn(f'url="{BOOTSTRAP}"', line)
                self.assertIn('dst-path="uvpn-install-083.rsc"', line)
                self.assertIn("check-certificate=yes", line)
                self.assertIn('/import file-name="uvpn-install-083.rsc"', line)
        self.assertNotRegex(text, r"uvpn07[67]Package|uvpn-install-07[67]\.rsc|uvpnVethPackage")
        for asset in (*TARS, "SHA256SUMS", "BUILD-INFO.json"):
            self.assertIn(f"{RELEASES}/download/{TAG}/{asset}", text)
        self.assertIn(':global uvpnRemove083 "DELETE-0.83b"', text)

    def test_github_integrity_and_clean_installation(self):
        loader = self.loader
        self.assertIn(f':local tag "{TAG}"', loader)
        self.assertIn(f':local api "https://api.github.com/repos/{REPO}/releases"', loader)
        self.assertIn('($metadata->"tag_name") != $tag', loader)
        self.assertIn('($metadata->"draft") = true', loader)
        self.assertIn('($item->"state") = "uploaded"', loader)
        self.assertNotIn("armUpxSetup", loader)
        self.assertNotIn("raw.githubusercontent.com", loader)
        for line in loader.splitlines():
            if "/tool fetch" in line:
                self.assertIn("check-certificate=yes", line)
        for name in ("$key", "$image"):
            self.assertIn(f'($api . "/assets/" . ($ids->{name}))', loader)
        for check in ('($item->"digest") != ($expectedHashes->$key)', '($item->"size") != ($sizes->$key)',
                      'Missing release asset', 'Existing installation files'):
            self.assertLess(loader.index(check), loader.index("/disk add type=tmpfs"))
            self.assertLess(loader.index(check), loader.index("/file add name=$target"))
        for script, first in ((loader, "/tool fetch"), (self.setup, "/file add name=$marker")):
            self.assertLess(script.index(':while (($vResult->"ok") != true)'), script.index(first))
            self.assertIn('[:terminal/ask', script)
            self.assertIn('[/system device-mode get fetch] != true', script)
        self.assertLess(loader.index("size] != $fileBytes"), loader.index("/import file-name="))
        self.assertLess(self.setup.index("image-id] != $digest"), self.setup.index("start-on-boot=yes"))
        self.assertLess(loader.index("Image verification did not complete"), loader.index("/container start $instance"))
        self.assertLess(loader.index("/container start $instance"), loader.index('"/02-enable-routing.rsc"'))

    def test_upx_staging_and_thresholds(self):
        def thresholds(script, field):
            return [int(value) for value in re.findall(r':(?:local|set) '+field+r' (\d+)', script)]

        for script, storage, ram, amounts, memory in (
            (self.loader, "required", "downloadRam", [256, 320, 48, 81], [96, 192]),
            (self.setup, "minimum", "stageRam", [160, 192, 47, 80], [64, 128]),
        ):
            self.assertEqual(thresholds(script, storage), [n * MIB for n in amounts])
            self.assertEqual(thresholds(script, ram), [n * MIB for n in memory])
            self.assertIn('[/system resource get free-memory] < $' + ram, script)
            self.assertIn('[/system resource get free-hdd-space] >= $' + storage, script)
            self.assertIn('[/disk get $disk free] >= $' + storage, script)
            self.assertIn(':local ramSlot "uvpn083ram"', script)
        self.assertLess(sum((KIT / name).stat().st_size for name in SCRIPTS), MIB)
        for arch in PLATFORMS:
            size = self.info["images"][f"universal-vpn-core-{arch}-upx.tar"]["bytes"]
            self.assertLessEqual(size, 32 * MIB)
        self.assertIn("tmpfs-max-size=48M", self.loader)
        self.assertIn(":set image $staged", self.setup)
        self.assertIn("[/system resource get free-hdd-space] < 16777216", self.setup)
        self.assertIn("memory-high=unlimited memory-max=unlimited", self.setup)
        cleanup = self.loader.split(":local releaseRam do={", 1)[1].split("/disk remove $owned", 1)[0]
        self.assertIn("[:pick $found 0] != $owned", cleanup)
        self.assertIn("and extracting=yes", cleanup)
        self.assertIn("Unexpected files", cleanup)
        self.assertLess(self.loader.index("dst-path=$archive"), self.loader.index("/import file-name="))
        self.assertLess(self.loader.index("/import file-name="), self.loader.index("$releaseRam owned="))
        self.assertLess(self.loader.rindex("$releaseRam owned="), self.loader.index("/container start $instance"))


if __name__ == "__main__":
    unittest.main()
