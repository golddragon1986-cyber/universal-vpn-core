"""Offline contracts for the profile-aware GitHub and Docker Hub kits."""
import hashlib
import gzip
import io
import json
from pathlib import Path
import tempfile
import unittest
import zipfile

if __package__:
    from . import dockerhub, profile_render, render
else:
    import dockerhub, profile_render, render


class InstallationProfileTest(unittest.TestCase):
    def test_embedded_catalog_covers_stock_upgrades_without_a_download(self):
        if __package__:
            from . import profile_catalog as cat
        else:
            import profile_catalog as cat
        bundle = json.loads(gzip.decompress(cat.BUNDLE.read_bytes()))
        self.assertEqual(bundle, cat.catalog())
        self.assertEqual(set(bundle['versions']), {'uvpnc-' + v for v in cat.VERSIONS})
        self.assertIn(bundle['worker'], bundle['step'])
        for marker, kit in bundle['versions'].items():
            self.assertEqual(len(kit['old']), 3)
            for i, body in enumerate(kit['files']):
                self.assertIn(marker, body)
                self.assertIn('UVPNC_INSTALL_PROFILE', body)
                self.assertNotIn(cat.sha(body.encode()), kit['old'][i])
        info = json.loads((cat.ROOT / 'version/0.97b/universal-vpn/BUILD-INFO.json').read_bytes())
        scripts = render.render(dict(info,installation_profile=True),'0.97b')
        self.assertEqual(bundle['versions']['uvpnc-0.97b']['files'],
                         [scripts[n].decode() for n in cat.STEPS])

    @classmethod
    def setUpClass(cls):
        cls.info = dict(json.loads((dockerhub.KIT / "BUILD-INFO.json").read_bytes()),
                        installation_profile=True)
        cls.files = render.render(cls.info, cls.info["version"])
        with tempfile.TemporaryDirectory() as directory:
            kit = Path(directory)
            (kit / "BUILD-INFO.json").write_text(json.dumps(cls.info))
            for name, blob in cls.files.items():
                (kit / name).write_bytes(blob)
            cls.hub = dockerhub.build("golddragon86/universal-vpn-core", kit).decode()
        cls.setup = cls.files["01-install.rsc"].decode()
        cls.loader = cls.files["install-latest.rsc"].decode()

    def test_release_gate(self):
        for version in ("0.83b","0.91b","0.95rc","0.97b"):
            self.assertFalse(profile_render.enabled({}, version))
        for version in ("0.971b","0.98b","1.0rc"):
            self.assertTrue(profile_render.enabled({}, version))
        with self.assertRaises(ValueError):
            profile_render.enabled({"installation_profile":"true"}, "0.97b")

    def test_prompts_and_handoff(self):
        for script in (self.loader, self.hub, self.setup):
            self.assertEqual(script.count('[$pfAsk '), 9)
            self.assertIn('[:len $result]=0 && !$4', script)
            self.assertIn(':if ([:len $result]=0) do={ :return $3 }', script)
            for i,(var,label,name) in enumerate(profile_render.NAMES):
                self.assertIn(f':global {var}',script)
                self.assertIn(f'[$pfAsk $pfVal{i} "{label}" "{name}" $pfSilent]',script)
                self.assertIn(f':set {var} ($pf->{i})',self.loader)
            self.assertIn('[:len $1]!=7', script)
            self.assertNotIn(':parse ', script)
        for script in (self.loader, self.hub):
            self.assertLess(script.index('[$pfValid $pf]'),script.index('/tool fetch'))
        for script in (self.setup,self.hub):
            self.assertIn('list=($pf->4) key=UVPNC_INSTALL_PROFILE',script)
            self.assertIn('mountlists=($pf->3) envlists=($pf->4)',script)
            self.assertIn('/user add name=($pf->6)',script)
            self.assertIn('/interface veth add name=($pf->1)',script)
            self.assertIn('/interface bridge add name=($pf->2)',script)
            self.assertIn('name=($pf->0)',script)
            self.assertIn('clients ($pf->5)',script)

    def test_integrity(self):
        self.assertLess(len(self.hub), 60 * 1024)
        for name,blob in self.files.items():
            self.assertLess(len(blob),60 * 1024)
            self.assertNotIn(b'#@',blob)
            if name == "install-latest.rsc":
                continue
            digest=hashlib.sha512(blob).hexdigest()
            self.assertIn(digest,self.loader)
            if name != "01-install.rsc":
                self.assertIn(digest,self.hub)
            if name in ("04-uninstall.rsc","05-profile.rsc"):
                self.assertIn(digest,self.setup)
        self.assertIn('"04-uninstall.rsc";"05-profile.rsc";"01-install.rsc"', self.loader)

    def test_existing_install_requires_explicit_consent_and_the_updated_panel(self):
        data = profile_render.archive_097(render.render, render.mapping)
        self.assertEqual(data, profile_render.archive_097(render.render, render.mapping))
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            self.assertEqual(set(archive.namelist()), {*dockerhub.STEPS, "05-profile.rsc", "upgrade-profile.rsc"})
            old = {name:archive.read(name) for name in archive.namelist()}
        source = old["upgrade-profile.rsc"].decode()
        self.assertIn('"uvpnc-0.97b"', source)
        self.assertNotIn("uvpnc-0.971b", source)
        self.assertIn('$uvpnEnableProfile="ENABLE"',source)
        self.assertNotIn('@WORKER',source)
        self.assertLess(source.index('profile_hash'),source.index('/system script set'))
        self.assertLess(source.index('Unexpected VETH worker'),source.index('/system script set'))
        for name in dockerhub.STEPS:
            self.assertIn(hashlib.sha512(old[name]).hexdigest(),source)

    def test_ownership_and_recovery(self):
        for name in dockerhub.STEPS:
            body=self.files[name].decode()
            self.assertIn('key="UVPNC_INSTALL_PROFILE"', body)
            self.assertIn('pf=$pf]',body)
            self.assertNotIn('"uvpn-main"',body)
            self.assertNotIn('"uvpn-main-br"',body)
        worker=self.files["05-profile.rsc"].decode()
        self.assertLess(worker.index('[$pfInspect '),worker.index('comment=("running,"'))
        self.assertIn('pBefore=$pfTo pf=$pfFrom',worker)
        self.assertIn('pBefore=$pfFrom pf=$pfTo',worker)
        self.assertIn('($wState->"profile_hash")=[:convert $3 from=raw to=hex transform=sha512]',worker)
        self.assertIn('renaming=([:tostr $pfFrom]!=[:tostr $pfTo])',worker)
        self.assertNotIn('/user set ($ids->"usr") name=',worker)
        self.assertLess(worker.index('No panel/REST confirmation'),worker.index('$pfFinish $pfFrom'))
        self.assertNotIn(':parse ',worker)
        self.assertIn('Shared mount list',worker)
        self.assertIn('Shared environment list',worker)
        self.assertIn('Shared firewall list',worker)
        self.assertIn('test-script=$pfWatch',self.files['02-enable-routing.rsc'].decode())

    def test_worker_accepts_only_paired_staged_paths_and_preserves_netwatch_layout(self):
        body=self.files["05-profile.rsc"].decode()
        self.assertIn('$root!=($prefix . "rootfs" . $suffix)',body)
        self.assertIn('Unexpected GOGC value',body)
        self.assertIn('[:find $2 "\\r\\n"]',body)
        self.assertIn(':set pfWatch ($pfWatch . "    ")',body)
        lines=[l for l in body.splitlines() if l.startswith(':set pfWatch ')]
        self.assertGreater(len(lines),100)
        self.assertTrue(all(l.endswith(' . $ending)') for l in lines))
        self.assertIn('Unexpected Netwatch script',body)
