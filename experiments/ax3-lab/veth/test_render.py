"""Static contract for the installer, handoff and recovery path. No network."""
import hashlib
import json
import re
import tempfile
import unittest
from pathlib import Path
if __package__:
    from .render import main, render, ram_bytes, VERSION, HERE
else:
    from render import main, render, ram_bytes, VERSION, HERE

def data():
    entries = {}
    for arch in ('armv7','arm64'):
        for upx in ('','-upx'):
            i=len(entries)+1
            entries[f'universal-vpn-core-{arch}{upx}.tar']={
                'bytes':18_000_000+i,'image_id':str(i)*64,'sha256':str(9-i)*64,
                'version':VERSION+upx, 'platform':'linux/arm/v7' if arch=='armv7' else 'linux/arm64',
            }
    return {'version':VERSION,'images':entries}

class UnifiedInstaller(unittest.TestCase):
    def setUp(self):
        images = {}
        self.info = {"version": "0.91b", "images": images}
        for arch, platform in (("armv7", "linux/arm/v7"), ("arm64", "linux/arm64"),
                               ("386", "linux/386"), ("amd64", "linux/amd64")):
            for suffix in ("", "-upx"):
                name = f"universal-vpn-core-{arch}{suffix}.tar"
                images[name] = {
                    "version": "0.91b" + suffix, "platform": platform,
                    "image_id": hashlib.sha256(("id:" + name).encode()).hexdigest(),
                    "sha256": hashlib.sha256(name.encode()).hexdigest(), "bytes": len(name),
                }
        self.scripts = render(self.info, "0.91b")
        self.loader = self.scripts["install-latest.rsc"].decode()
        self.setup = self.scripts["01-install.rsc"].decode()

    def test_routeros_owns_wan_even_with_multiple_gateways(self):
        info = self.info
        info["version"] = "0.92b"
        for row in info["images"].values():
            row["version"] = row["version"].replace("0.91b",info["version"])
        setup = render(info, info["version"])["01-install.rsc"].decode()
        self.assertNotIn("immediate-gw", setup)
        self.assertNotIn("WAN bypass", setup)
        self.assertNotIn("/routing table add name=uvpn-main-direct", setup)
        self.assertIn("out-interface-list=WAN", setup)
        self.assertIn("gateway=$vGw", setup)

    def test_previous_unified_kit_is_unchanged(self):
        path = HERE.parents[2] / "version/0.91b/universal-vpn"
        info = json.loads((path/"BUILD-INFO.json").read_text(encoding="utf-8"))
        for name, payload in render(info, info["version"]).items():
            self.assertEqual(payload, (path/name).read_bytes())

    def test_current_disk_budgets_apply_to_both_steps(self):
        repo = HERE.parents[2]
        for version in ("0.93b","0.94b","0.95rc","0.95b","0.96b","0.97b","0.971b","0.98b"):
            kit = repo / "version" / version / "universal-vpn"
            info = json.loads((kit / "BUILD-INFO.json").read_bytes())
            scripts = render(info, version)
            for name, data in scripts.items():
                self.assertEqual(data, (kit / name).read_bytes())
                if version == "0.98b" and name in ("install-latest.rsc", "01-install.rsc", "04-uninstall.rsc", "05-profile.rsc"):
                    self.assertEqual(data, (repo / "scripts" / name).read_bytes())
            self.assertIn(f"/v{version}/version/{version}/universal-vpn/".encode(), scripts["install-latest.rsc"])
            self.assertNotIn(b"/main/scripts/", scripts["install-latest.rsc"])
            loader = scripts["install-latest.rsc"].decode()
            setup = scripts["01-install.rsc"].decode()
            self.assertNotIn("includes 15 MiB", loader)
            self.assertIn("$freeBytes >= $fullBytes", loader)
            self.assertIn(":local minimum ($fullBytes - 1048576)", setup)
            self.assertIn("get free-hdd-space] >= $minimum", setup)
            self.assertIn("get $disk free] >= $minimum", setup)
            for script in (loader, setup):
                self.assertIn(f":local fullBytes {85 * 1024**2}\n", script)
                self.assertIn(f":local upxBytes {50 * 1024**2}\n", script)
                self.assertNotIn(":set upxBytes", script)
                self.assertEqual(script.count(":set fullBytes"), 2)
                for model, mib in (("386", 90), ("amd64", 95)):
                    self.assertIn(f':if ($model="{model}") do={{ :set fullBytes {mib * 1024**2} }}', script)
                for model in ("386", "amd64"):
                    self.assertIn(f'"universal-vpn-core-{model}.tar"={192 * 1024**2}', script)
                    self.assertIn(f'"universal-vpn-core-{model}-upx.tar"={256 * 1024**2}', script)
                self.assertIn('"universal-vpn-core-armv7-upx.tar"=104857600', script)
            payload = scripts["01-install.rsc"]
            self.assertIn(f'"01-install.rsc"={len(payload)}', loader)
            self.assertIn(f'"01-install.rsc"="{hashlib.sha512(payload).hexdigest()}"', loader)

    def test_select_and_recheck_same_disk_and_ram_budgets(self):
        limits = (HERE / "legacy-disk-091.rsc").read_text().strip()
        targets = (HERE / "targets.rsc").read_text().strip().replace("#@DISK_LIMITS@", limits)
        for script in (self.loader, self.setup):
            self.assertIn(targets, script)
            self.assertIn("uvpn091ram", script)
            for cpu in ("arm", "arm64", "x86", "i386", "i686", "x86_64", "amd64", "x86-64"):
                self.assertIn(f'($arch="{cpu}")', script)
            for value in ("100", "50", "129", "65"):
                self.assertIn(str(int(value)*1024**2), script)
            for arch, full, upx in (("armv7", 48, 100), ("arm64", 60, 120),
                                    ("386", 192, 256), ("amd64", 192, 256)):
                for suffix, need in (("", full), ("-upx", upx)):
                    key = f'universal-vpn-core-{arch}{suffix}.tar'
                    row = self.info["images"][key]
                    self.assertIn(f'"{key}"={need*1024**2}', script)
                    self.assertIn(f'"{key}"={row["bytes"]}', script)
                    self.assertIn(f'"{key}"="sha256:{row["sha256"]}"', self.loader)
                    self.assertIn(f'"{key}"="{row["image_id"]}"', self.setup)
        self.assertIn('($fullBytes - 1048576)', self.setup)
        self.assertIn('($upxBytes - 1048576)', self.setup)
        self.assertIn('($ramBytes->$tarName) - ($tarBytes->$tarName)', self.setup)
        self.assertIn('Provisional x86 thresholds', self.loader)
        self.assertEqual(self.loader.count(':if (!$pcModel) do={ :put ("   Previous RAM peak:'), 2)
        self.assertIn("tmpfs-max-size=48M", self.loader)
        self.assertIn("tmpfs-max-size=64M", self.loader)
        self.assertIn("uvpn091Package", self.loader)
        self.assertIn("uvpn091Disk", self.loader)
        self.assertIn("uvpnRemove091", self.scripts["04-uninstall.rsc"].decode())
        self.assertIn('2 $firstImage]', self.loader)
        self.assertIn('0 cancels]: " $index 1]', self.loader)

    def test_direct_fetch_for_all_four_steps_and_asset_api_only_for_tar(self):
        self.assertIn(':local tag "v0.91b"', self.loader)
        self.assertIn('https://raw.githubusercontent.com/golddragon1986-cyber/'
                      'universal-vpn-core/v0.91b/version/0.91b/universal-vpn/', self.loader)
        self.assertNotIn("releases/download/", self.loader)
        self.assertNotIn("releases/latest/download/", self.loader)
        self.assertIn(':local files {$image}', self.loader)
        self.assertEqual(self.loader.count('"/assets/"'), 1)
        self.assertIn('($ids->$image)', self.loader)
        self.assertIn('dst-path=$archive check-certificate=yes', self.loader)
        self.assertIn('url=($stepRoot . $key) dst-path=$destination check-certificate=yes', self.loader)
        self.assertLess(self.loader.index("transform=sha512"), self.loader.index("/import file-name=$setupFile"))
        for name, payload in self.scripts.items():
            if name == "install-latest.rsc":
                continue
            self.assertLess(len(payload), 60 * 1024)
            self.assertIn(f'"{name}"={len(payload)}', self.loader)
            self.assertIn(f'"{name}"="{hashlib.sha512(payload).hexdigest()}"', self.loader)
        self.assertIn(hashlib.sha512(self.scripts["04-uninstall.rsc"]).hexdigest(), self.setup)

    def test_reject_incomplete_manifest_and_wrong_or_oversized_tar(self):
        for name, entry in self.info["images"].items():
            limit = (32 if "arm" in name else 64)*1024**2
            original = entry["bytes"]
            entry["bytes"] = limit
            render(self.info, "0.91b")
            entry["bytes"] += 1
            with self.assertRaises(ValueError):
                render(self.info, "0.91b")
            entry["bytes"] = original
            for field in ("version", "platform"):
                old = entry.pop(field)
                with self.assertRaises(ValueError):
                    render(self.info, "0.91b")
                entry[field] = old
        self.info["images"].pop(name)
        with self.assertRaises(ValueError):
            render(self.info, "0.91b")

    def test_cli_uses_release_version_and_preserves_its_instructions(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            (folder/"BUILD-INFO.json").write_text(json.dumps(self.info))
            (folder/"README.md").write_bytes(b"0.91b")
            for name in self.info["images"]:
                (folder/name).write_bytes(name.encode())
            main(folder, github=True)
            for name, payload in self.scripts.items():
                self.assertEqual((folder/name).read_bytes(), payload)
            self.assertEqual((folder/"README.md").read_bytes(), b"0.91b")
            self.assertIn(hashlib.sha256(self.scripts["install-latest.rsc"]).hexdigest(),
                          (folder/"SHA256SUMS").read_text())

    def test_09_installer_still_reproduces_published_scripts(self):
        folder = HERE.parents[2] / "version/0.9b/universal-vpn"
        info = json.loads((folder/"BUILD-INFO.json").read_bytes())
        for name, payload in render(info, "0.9b").items():
            self.assertEqual(payload, (folder/name).read_bytes(), name)


class RouterOSGuardInstaller(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        path = HERE.parents[2] / "version/0.95b/universal-vpn/BUILD-INFO.json"
        cls.info = json.loads(path.read_bytes())
        cls.scripts = render(dict(cls.info, routeros_guard=True), "0.95b")

    def test_future_kits_default_to_guard_without_changing_pinned_versions(self):
        for version in ("0.95b", "0.95rc", "0.951b", "0.96rc", "1.0b"):
            with self.subTest(version=version):
                images = {name: dict(row, version=row["version"].replace("0.95b", version))
                          for name, row in self.info["images"].items()}
                scripts = render(dict(self.info, version=version, images=images), version)
                self.assertEqual(b"/tool netwatch add name=uvpn-guard" in scripts["02-enable-routing.rsc"],
                                 version not in ("0.95b", "0.95rc"))
        with self.assertRaises(ValueError):
            render(dict(self.info, routeros_guard="true"), "0.95b")
        with self.assertRaises(ValueError):
            render(dict(data(), routeros_guard=True))

    def test_exact_staging_slots_for_routing_and_removal(self):
        for release in ("0.96b", "0.97b"):
            with self.subTest(version=release):
                self.check_staging_slots(release)

    def check_staging_slots(self, release):
        images = {name: dict(row, version=row["version"].replace("0.95b", release))
                  for name, row in self.info["images"].items()}
        scripts = render(dict(self.info, version=release, images=images), release)
        for name in ("02-enable-routing.rsc", "03-disable-routing.rsc", "04-uninstall.rsc"):
            script = scripts[name].decode("ascii")
            start = script.index(':local rootPath [:tostr [/container get $instance root-dir]]')
            end = script.index(':if ($rootPath != $root && $rootPath != ("/" . $root)) do={ :error "Unexpected container root directory" }')
            self.assertLess(script.index(f'contents] != "uvpnc-{release}"'), start)
            gate = script[start:end]
            slots = re.findall(r':foreach suffix in=\{([^}]+)\}', gate)
            self.assertEqual(slots, ['"-usb-a";"-usb-b"'])
            self.assertIn(':if ($rootPath=("/" . $base . "/rootfs" . $suffix) || '
                          '$rootPath=($base . "/rootfs" . $suffix)) do={:set root ($base . "/rootfs" . $suffix)}', gate)
            self.assertEqual(gate.count(":set root "), 1)
            for base in ("universal-vpn", "flash/universal-vpn", "usb1-part1/universal-vpn"):
                with self.subTest(script=name, base=base):
                    suffixes = [""] + [s.strip('"') for s in slots[0].split(';')]
                    accepted = {prefix + base + "/rootfs" + s for s in suffixes for prefix in ("", "/")}
                    for root in ("rootfs", "rootfs-usb-a", "rootfs-usb-b"):
                        self.assertIn(base + "/" + root, accepted)
                        self.assertIn("/" + base + "/" + root, accepted)
                    for root in ("rootfs-usb-c", "rootfs-usb-a/sub", "rootfs-usb-bak", "rootfs-093",
                                 "data", "../rootfs-usb-a", "layers"):
                        self.assertNotIn("/" + base + "/" + root, accepted)
                    self.assertNotIn("//" + base + "/rootfs-usb-a", accepted)
                    self.assertNotIn("/other/" + base + "/rootfs-usb-b", accepted)

    def test_preflight_before_download_and_mutations_without_new_privileges(self):
        for name, first in (("install-latest.rsc", "/tool fetch"),
                            ("01-install.rsc", "/file add name=$marker"),
                            ("02-enable-routing.rsc", "/ip route add")):
            script = self.scripts[name].decode("ascii")
            for check in ("Existing UvpnC guard", "active WAN list member", "get allow-remote-requests",
                          "must not use the UvpnC container", "real IPv4 answer for example.org"):
                self.assertLess(script.index(check), script.index(first))
            self.assertIn('{"servers";"dynamic-servers";"use-doh-server"}', script)
            self.assertIn('in={"@";"/";":"}', script)
            self.assertNotIn("/ip dns set", script)
            self.assertNotIn("/system device-mode update", script)
        setup = self.scripts["01-install.rsc"]
        self.assertIn(b"/user group add name=uvpn-main-rest policy=read,write,api,rest-api\n", setup)
        self.assertNotIn(b"/tool netwatch add", setup)
        loader = self.scripts["install-latest.rsc"]
        self.assertLess(loader.index(b"/container start $instance"), loader.index(b'/import file-name=($target . "/02-'))
        for name, raw in self.scripts.items():
            if name != "install-latest.rsc":
                self.assertLess(len(raw), 60 * 1024)
                self.assertIn(hashlib.sha512(raw).hexdigest().encode(), loader)
        self.assertIn(hashlib.sha512(self.scripts["04-uninstall.rsc"]).hexdigest().encode(), setup)

    def test_guard_after_readiness_and_dns_rules_inside_activation_rollback(self):
        script = self.scripts["02-enable-routing.rsc"].decode("ascii")
        original = (HERE / "guard.rsc").read_text(encoding="ascii").strip()
        self.assertIn(original.removeprefix("{\n").removesuffix("\n}"), script)
        self.assertEqual(script.count("/tool netwatch add name=uvpn-guard"), 1)
        seq = ["Container DNS did not answer", "VETH changed while waiting", ":onerror ugActivation in={",
               "/ip route add", "/ip firewall nat add chain=dstnat", "destination=$firstNat",
               ':local ugMode "open"', ':local ugDNS "router"', ":local ugPolicyOnly false",
               "/api/native/upgrade-check", "/tool netwatch add name=uvpn-guard",
               "UvpnC guard installation failed", "/ip firewall nat remove $id",
               "/ip firewall filter remove $id", "/ip route remove $id",
               "activation rules removed: \" . $ugActivation", "Client IPv4 DNS interception"]
        pos = [script.index(token) for token in seq]
        self.assertEqual(pos, sorted(pos))

    def test_remove_owned_guard_only_and_before_other_mutations(self):
        for name, first in (("03-disable-routing.rsc", "/ip firewall nat remove $id"),
                            ("04-uninstall.rsc", "/container stop $instance")):
            script = self.scripts[name].decode("ascii")
            seq = ["Unrecognized Fake-IP route", ":local ugPresent", ":if ($ugPresent) do={",
                   "Unrecognized UvpnC guard or VETH", "Missing or shared UvpnC guard chains",
                   "Guard hooks changed", "Foreign rules in the guard chains",
                   "/tool netwatch disable $ugWatch", "/tool netwatch remove $ugWatch", first]
            pos = [script.index(token) for token in seq]
            self.assertEqual(pos, sorted(pos))
            self.assertIn('comment="uvpn-guard/v1" and dns-server=[:toip $vIp]', script)
            self.assertNotIn("/tool netwatch remove [find", script)


class Installer(unittest.TestCase):
    def test_pc_is_distinct_from_arm_bootstrap(self):
        images = {}
        for i, cpu in enumerate(("386", "amd64")):
            for j, suffix in enumerate(("", "-upx")):
                images[f"universal-vpn-core-{cpu}{suffix}.tar"] = {
                    "platform": "linux/" + cpu, "version": "0.9b" + suffix,
                    "image_id": str(i * 2 + j + 1) * 64, "sha256": "a" * 64, "bytes": 35 * 1024**2,
                }
        meta = {"version": "0.9b", "images": images}
        scripts = render(meta, "0.9b", pc=True)
        self.assertNotIn("install-latest.rsc", scripts)
        source = scripts["01-install.rsc"].decode()
        self.assertNotRegex(source, "arm64|armv7|uvpn083")
        self.assertIn('($arch="x86_64")', source)
        self.assertIn('($arch!="x86")', source)
        self.assertIn(hashlib.sha512(scripts["04-uninstall.rsc"]).hexdigest(), source)
        with self.assertRaises(ValueError):
            render(meta, "0.9b")
        images["universal-vpn-core-386.tar"]["platform"] = "linux/amd64"
        with self.assertRaises(ValueError):
            render(meta, "0.9b", pc=True)

    def setUp(self):
        self.info=data()
        self.files={k:b.decode() for k,b in render(self.info).items()}
        self.setup=self.files['01-install.rsc']
        self.loader=self.files['install-latest.rsc']
        self.worker=self.setup.split('/system script add name=uvpn-main-veth-change',1)[1]

    def test_interactive_conflict_precedes_changes(self):
        for script,first in [(self.loader,'/tool fetch'),(self.setup,'/file add name=$marker')]:
            self.assertLess(script.index(':while (($vResult->"ok") != true)'),script.index(first))
            veth=script[script.index(':global uvpnVethAddress'):]
            self.assertEqual(veth.count('[:terminal/ask'),2)
            self.assertIn(':if ($vQuiet)',script)
            self.assertLess(veth.index(':set uvpnVethAddress\n'),veth.index('[:terminal/ask'))
            self.assertIn('172.31.41.2/24',script)
            self.assertNotIn(':parse ',script)
        self.assertIn(':set uvpnVethAddress $vCidr',self.loader)
        self.assertIn(':set uvpnVethGateway $vGw',self.loader)
        self.assertNotIn('armUpxSetup',self.loader)
        for path in ('/ip route','/interface veth','/ip arp','/ip pool','/ip address','/ip dhcp-server lease','/ip dns'):
            self.assertIn(path,(HERE/'validate.rsc').read_text())

    def test_image_and_disk_choices_before_veth_and_downloads(self):
        loader=self.loader
        image=loader.index('[$askNumber ("Image ')
        disk=loader.index('[$askNumber "Disk ')
        for key in ('uvpn083Package','uvpn083Disk'):
            self.assertLess(loader.index(':set '+key+'\n'),image)
        self.assertLess(loader.index('Clean installation only'),image)
        self.assertLess(image,disk)
        self.assertLess(disk,loader.index(':global uvpnVethAddress'))
        self.assertLess(loader.index('Installation cancelled'),loader.index('/tool fetch'))
        self.assertIn('[:tostr $number] = $reply',loader)
        self.assertIn('$number >= 1 && $number <= $2',loader)
        self.assertIn(':set diskChoice [:pick $choices ($pickDisk - 1)]',loader)
        self.assertNotIn('Multiple suitable ext4 disks',loader)
        self.assertNotIn('$internalFits',loader)

    def test_enter_selects_only_an_available_default(self):
        menu=self.loader
        self.assertIn(':set reply [:terminal/ask $1]',menu)
        self.assertLess(menu.index('[:typeof $reply] != "str"'),menu.index('[:len $reply] = 0'))
        self.assertIn(':if ([:len $reply] = 0) do={ :return $3 }',menu)
        self.assertIn(':if ($reply = "0") do={ :error "Installation cancelled" }',menu)
        self.assertIn('[:len $fullDisks] = 0 && [:len $upxDisks] = 0',menu)
        self.assertIn(':if ([:len $fullDisks] = 0) do={ :set firstImage 2 }',menu)
        self.assertIn('2 $firstImage]',menu)
        self.assertIn('0 cancels]: " $index 1]',menu)
        self.assertNotIn('0 or Enter cancels',menu)

    def test_ram_is_peak_plus_twenty_percent_rounded_up_to_four_mib(self):
        mib=1024**2
        self.assertEqual(ram_bytes(10*1024),12*mib)
        self.assertEqual(ram_bytes(10*1024+1),16*mib)
        self.assertEqual(ram_bytes(10*1024-1),12*mib)
        for variant,peak,limit in [('armv7',38.7,48),('armv7-upx',81.8,100),
                                   ('arm64',48.9,60),('arm64-upx',97.1,120)]:
            name=f'universal-vpn-core-{variant}.tar'
            for script in (self.loader,self.setup):
                self.assertIn(f'"{name}"={limit*mib}',script)
            self.assertIn(f'"{name}"="{peak}"',self.loader)
        self.assertIn(':local stageRam (($ramBytes->$tarName) - ($tarBytes->$tarName))',self.setup)
        self.assertEqual(self.setup.count('[/system resource get free-memory] < $stageRam'),2)

    def test_menu_uses_the_matching_ram_limit(self):
        loader=self.loader
        self.assertIn('15 MiB for subscriptions and logs', loader)
        self.assertIn('0.81b peak + 20%', loader)
        for field,tar in [('full','plain'),('upx','packed')]:
            self.assertIn(f':local {field}Peak ($ramPeaks->${tar})',loader)
            self.assertIn(f':local {field}Ram ($ramBytes->${tar})',loader)
        self.assertEqual(loader.count('Previous RAM peak:'), 2)
        self.assertIn(':set required $fullBytes',loader)
        self.assertIn(':set required $upxBytes',loader)
        self.assertIn('$freeRam >= $fullRam && $freeBytes >= $fullBytes',loader)
        self.assertIn('$freeRam >= $upxRam && $freeBytes >= $upxBytes',loader)

    def test_disk_eligibility_and_recheck(self):
        loader=self.loader
        for field,mib in [('fullBytes',100),('upxBytes',50)]:
            self.assertIn(f'{field} {mib*1048576}',loader)
        for check in ('[/disk get $disk mounted] = true','[/disk get $disk fs] = "ext4"',
                      '[/disk get $disk mount-read-only] = false','[/disk get $disk type] != "tmpfs"',
                      '[:len [/file find where name=$folder]] = 0','[:len [/file find where name=$internal]] = 0',
                      '[:pick $found 0] != $2','[/disk get $2 free] < $3'):
            self.assertIn(check,loader)
        self.assertIn(':local diskOrder {"internal"}',loader)
        self.assertIn(':set target $internal',loader)
        self.assertIn(':set internal "flash/universal-vpn"',loader)
        verify='$checkTarget $diskChoice ($diskIds->$diskChoice) $required $target'
        self.assertLess(loader.index(verify),loader.index('/tool fetch'))
        self.assertLess(loader.index('dst-path=$archive'),loader.rindex(verify))
        self.assertLess(loader.rindex(verify),loader.index('/file add name=$target'))
        self.assertIn(':local setupFile ($target . "/01-install.rsc")',loader)
        self.assertIn('/import file-name=$setupFile',loader)
        self.assertIn('/import file-name=($target . "/02-enable-routing.rsc")',loader)

    def test_bundle_and_dynamic_addresses(self):
        for name,row in self.info['images'].items():
            self.assertIn('"'+name+'"="'+row['image_id']+'"',self.setup)
            self.assertIn(f'"{name}"={row["bytes"]}',self.setup)
        for name,script in self.files.items():
            self.assertLess(len(script),65535)
            self.assertNotIn('#@',script)
            self.assertNotIn('0.76b',script)
            self.assertNotIn('uvpn076',script)
            self.assertNotIn('veth1',script)
            self.assertNotIn('\r',script)
            if name != 'install-latest.rsc':
                self.assertIn('uvpnc-'+VERSION,script)
            self.assertNotIn('172.31.41.',script.replace('"172.31.41.2/24"',''))
            self.assertNotIn('uvpn-main-rest policy=read,write,policy',script)
            if name.startswith(('02','03','04')):
                self.assertIn('UVPNC_VETH_CIDR',script)
                self.assertIn('UVPNC_VETH_GATEWAY',script)
                self.assertIn('manual|pending|running',script)
        self.assertIn('address=$vCidr gateway=$vGw',self.setup)
        self.assertIn('subject-alt-name=DNS:uvpn-main-router.invalid',self.setup)
        self.assertIn('policy=read,write,api,rest-api',self.setup)
        self.assertNotIn('dont-require-permissions=yes',self.setup)
        self.assertIn('get scheduler]) do={',self.worker)
        self.assertNotIn('device-mode update',self.setup)
        self.assertIn('system scheduler remove',self.files['04-uninstall.rsc'])
        self.assertIn(':global uvpnRemove083',self.files['04-uninstall.rsc'])
        self.assertIn('"DELETE-0.83b"',self.files['04-uninstall.rsc'])

    def test_release_pins_git_assets_before_writes(self):
        loader=self.loader
        self.assertIn(':local tag "v0.83b"',loader)
        self.assertIn(':global uvpn083Package',loader)
        self.assertIn('https://api.github.com/repos/golddragon1986-cyber/universal-vpn-core/releases',loader)
        self.assertIn('"/tags/" . $tag',loader)
        self.assertRegex(loader,r':local stepRoot "https://raw\.githubusercontent\.com/golddragon1986-cyber/universal-vpn-core/[0-9a-f]{40}/scripts/"')
        for name in ('01-install.rsc','04-uninstall.rsc'):
            data=self.files[name].encode('ascii')
            self.assertIn(f'"{name}"="{hashlib.sha512(data).hexdigest()}"',loader)
            self.assertIn(f'"{name}"={len(data)}',loader)
        self.assertLess(loader.index("transform=sha512"),loader.index("/import file-name=$setupFile"))
        self.assertIn('($metadata->"tag_name") != $tag',loader)
        self.assertIn('($metadata->"draft") = true',loader)
        for line in loader.splitlines():
            if '/tool fetch' in line:
                self.assertIn('check-certificate=yes',line)
        self.assertEqual(loader.count('"sha256:'),6)
        for name,row in self.info['images'].items():
            self.assertIn(f'"{name}"="sha256:{row["sha256"]}"',loader)
            self.assertIn(f'"{name}"={row["bytes"]}',loader)
        for name,payload in render(self.info).items():
            if name in ('install-latest.rsc','01-install.rsc','04-uninstall.rsc'):continue
            self.assertIn(f'"{name}"="sha256:{hashlib.sha256(payload).hexdigest()}"',loader)
            self.assertIn(f'"{name}"={len(payload)}',loader)
        for check in ('($item->"digest") != ($expectedHashes->$key)', '($item->"size") != ($sizes->$key)',
                      'Missing release asset', 'Existing installation files'):
            self.assertLess(loader.index(check),loader.index('/disk add type=tmpfs'))
            self.assertLess(loader.index(check),loader.index('/file add name=$target'))
        self.assertLess(loader.index('Invalid download'),loader.index('/import file-name='))
        self.assertLess(self.setup.index('image-id] != $digest'),self.setup.index('start-on-boot=yes'))
        self.assertLess(loader.index('Image verification did not complete'),loader.index('/container start $instance'))
        self.assertLess(loader.index('/container start $instance'),loader.index('"/02-enable-routing.rsc"'))

    def test_rest_preflight_and_rollback(self):
        guard=(HERE/'check-rest.rsc').read_text(encoding='ascii').strip()
        self.assertLess(self.loader.index(guard),self.loader.index('/tool fetch'))
        self.assertLess(self.setup.index(guard),self.setup.index('/file add name=$marker'))
        for token in ('disabled] != true','port] != 443','certificate] != "none"','disabled=no and port=8443'):
            self.assertIn(token,guard)
        self.assertNotIn('www-ssl already has address restrictions',self.setup)
        activate=self.setup.index('/ip service set $restService disabled=no')
        self.assertLess(self.setup.index('Cannot verify www-ssl backup'), activate)
        self.assertLess(self.setup.index('www-ssl changed during installation'),activate)
        self.assertIn('certificate=uvpn-main-rest available-from=($vIp . "/32")',self.setup)
        self.assertIn('disabled=yes port=443 certificate=none available-from=$serviceAddresses',self.setup)
        self.assertIn('($base . "/www-ssl-before.json")',self.setup)

    def test_rest_uninstall_preserves_access_list(self):
        remove=self.files['04-uninstall.rsc']
        self.assertIn(hashlib.sha512(remove.encode('ascii')).hexdigest(),self.setup)
        for script in (self.setup,remove):
            self.assertIn('UVPNC_WWW_SSL_SHA512',script)
            self.assertNotIn('available-from=""',script)
        for guard in ('Incomplete www-ssl backup','www-ssl backup checksum mismatch','Invalid www-ssl backup','REST service ownership changed'):
            self.assertLess(remove.index(guard),remove.index('/container stop'))
        restore=remove.index('disabled=yes port=443 certificate=none available-from=$restoreFrom')
        self.assertLess(restore,remove.index('/file remove $aclFile'))
        self.assertLess(restore,remove.index('/container envs remove'))

    def test_tmpfs_for_all_images(self):
        for script in (self.loader,self.setup):
            self.assertIn(':local ramSlot "uvpn083ram"',script)
            self.assertIn(':set model "arm64"',script)
            self.assertIn(':local model "armv7"',script)
            self.assertIn(' . $model . "-upx.tar"',script)
            self.assertIn('type="tmpfs"',script)
        self.assertIn('tmpfs-max-size=48M smb-sharing=no media-sharing=no',self.loader)
        self.assertIn('($ramSlot . "/" . $image)',self.loader)
        self.assertIn('($ramSlot . "/" . $packed)',self.setup)
        self.assertIn('($ramSlot . "/" . $plain)',self.setup)
        self.assertIn(':local image ($ramSlot . "/" . $tarName)',self.setup)
        self.assertIn('size] != ($tarBytes->$tarName)',self.setup)
        self.assertIn('file=$image interface=uvpn-main-veth root-dir=$root',self.setup)
        self.assertIn('Place exactly one matching TAR',self.setup)
        self.assertLess(self.loader.index('dst-path=$archive'), self.loader.index(':set files {'))
        self.assertNotIn(':if ($upx)', self.loader)
        self.assertEqual(self.loader.count('dst-path=$archive'),1)
        self.assertEqual(self.loader.count('/disk add type=tmpfs'),1)
        self.assertIn(':set files {"02-enable-routing.rsc";"03-disable-routing.rsc"}',self.loader)
        self.assertIn(':foreach key in={"04-uninstall.rsc";"01-install.rsc"}',self.loader)
        self.assertLess(self.setup.index('image-id] != $digest'),self.setup.index('[$releaseRam owned='))
        self.assertLess(self.setup.index('[$releaseRam owned='),self.setup.index('/container set $instance start-on-boot=yes'))
        self.assertLess(self.loader.index('RAM disk not released'),self.loader.index('/container start $instance'))
        for script in (self.loader,self.setup):
            for marker in ('RAM disk identity changed','RAM disk mount changed','Extraction still in progress','Unexpected files'):
                self.assertLess(script.index(marker),script.index('/disk remove $owned'))
        for mib in (100,50,48,60,120):self.assertIn(str(mib*1024*1024),self.loader)
        for mib in (99,49,48,100,60,120,16):self.assertIn(str(mib*1024*1024),self.setup)
        self.assertNotIn('167772160',self.setup)
        self.assertNotIn('84934656',self.loader)

    def test_release_instructions(self):
        guide=(HERE/'README.md').read_text(encoding='utf-8')
        repo='golddragon1986-cyber/universal-vpn-core'
        self.assertIn('https://raw.githubusercontent.com/'+repo+'/',guide)
        self.assertEqual(guide.count('/scripts/install-latest.rsc'),1)
        self.assertIn('/scripts/01-install.rsc',guide)
        self.assertIn('100 МиБ',guide)
        self.assertIn('50 МиБ',guide)
        self.assertNotIn('/disk remove',guide)
        for asset in (*self.info['images'],'SHA256SUMS','BUILD-INFO.json'):
            self.assertIn(f'https://github.com/{repo}/releases/download/v{VERSION}/{asset}',guide)
        for variant in ('plain','upx'):
            self.assertIn(f':global uvpn083Package "{variant}"',guide)
        self.assertIn(f':global uvpnRemove083 "DELETE-{VERSION}"',guide)
        for name in (*self.files,'uvpn083ram','uvpnVethAddress','uvpnVethGateway','uvpnVethNoPrompt'):
            self.assertIn(name,guide)

    def test_fetch_disabled_preserves_recovery_and_never_switches(self):
        guard='[/system device-mode get fetch] != true'
        for script,first in [(self.loader,'/tool fetch'),(self.setup,'/file add name=$marker'),
                             (self.files['02-enable-routing.rsc'],'/tool fetch')]:
            self.assertLess(script.index(guard), script.index(first))
        w=self.worker
        for action in ('/container stop','/interface veth set','comment=("running,"', '$wSwitch $wNew $wOld'):
            self.assertLess(w.index(guard),w.index(action))
        blocked=w[w.index(guard):w.index(':local wStarted')]
        self.assertIn('!$wRetry && [/ip firewall address-list get $wSlot comment]=$wNote',blocked)
        self.assertIn('comment=("failed," . $wToken . ",fetch")',blocked)
        self.assertIn(':error "VETH requires fetch=yes',blocked)

    def test_transaction(self):
        w=self.worker
        for pattern in ('/interface veth set','/ip address set','/ip service set','/user set',
                        '/container envs set','/ip firewall filter set','/ip firewall nat set',
                        '/ip route set','/routing rule set','native/veth-health'):
            self.assertIn(pattern,w)
        self.assertLess(w.index('owned=true'),w.index('comment=("running,"'))
        self.assertLess(w.index('comment=("running,"'),w.index('$wSwitch $wOld $wNew'))
        self.assertLess(w.index('![$wReady $wNew $wToken]'),w.index('comment=("applied,"'))
        self.assertIn('$wSwitch $wNew $wOld',w)
        self.assertIn('[$wReady $wOld $wToken]',w)
        self.assertIn(':if ($wRetry)',w)

    def test_bad_release_is_refused(self):
        for key,bad in [('image_id','not-a-hash'),('sha256','Z'*64),('bytes',40*1024*1024),
                        ('bytes',0),('bytes',True),('platform','linux/arm64'),('version',VERSION)]:
            info=data()
            info['images']['universal-vpn-core-armv7-upx.tar'][key]=bad
            with self.assertRaises(ValueError):render(info)
        for tar in self.info['images']:
            bad=data()
            bad['images'][tar]['bytes']=32*1024*1024+1
            with self.assertRaises(ValueError):render(bad)
        for arg in ({'version':'0.76b'}, {'version':VERSION,'images':{}}):
            with self.assertRaises(ValueError):render(arg)

    def test_worker_accepts_only_the_owned_disabled_direct_binding(self):
        w=self.worker
        self.assertIn('bridge="uvpn-main-br" and interface="uvpn-main-veth" and disabled=yes and comment=$vTag',w)
        self.assertIn('interface=$wLink and comment=$wBase',w)
        self.assertIn('interface=$wLink and comment=$wTag',w)
        self.assertIn('($wR->"in-interface")=$wLink',w)
        self.assertIn('Bridge ownership changed',w)

    def test_archive_sha256_and_manifest(self):
        with tempfile.TemporaryDirectory() as work:
            folder=Path(work)
            info=data()
            for name,item in info['images'].items():
                payload=name.encode()
                (folder/name).write_bytes(payload)
                item.update(bytes=len(payload),sha256=hashlib.sha256(payload).hexdigest())
            (folder/'BUILD-INFO.json').write_text(json.dumps(info),encoding='utf-8')
            # A same-size edit must fail before any generated file is written.
            (folder/name).write_bytes(b'x'*len(payload))
            with self.assertRaisesRegex(ValueError,'SHA-256'):main(folder,github=True)
            self.assertFalse((folder/'01-install.rsc').exists())
            (folder/name).write_bytes(payload)
            main(folder)
            self.assertFalse((folder/'install-latest.rsc').exists())
            main(folder,github=True)
            for name,payload in render(info).items():
                self.assertEqual((folder/name).read_bytes(),payload)
            expected=''.join(f'{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n'
                             for p in sorted(folder.iterdir(),key=lambda path:path.name) if p.name!='SHA256SUMS')
            self.assertEqual((folder/'SHA256SUMS').read_bytes(),expected.encode())

if __name__=='__main__':unittest.main()
