"""Static contract for the RouterOS bootstrap, standalone installer and release manifest."""
import hashlib
import json
from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[1]
KIT = ROOT / "version/0.76b/universal-vpn"
IMAGES = json.loads((KIT / 'BUILD-INFO.json').read_text(encoding="utf-8"))['images']
LOADER = (KIT / "install-latest.rsc").read_text(encoding="utf-8")
SETUP = (KIT / "01-install.rsc").read_text(encoding="utf-8")
MIB = 1024**2


class Installer076(unittest.TestCase):
    def test_assets_and_version(self):
        names = {f'universal-vpn-core-{arch}{suffix}.tar'
                 for arch in ('armv7','arm64') for suffix in ('','-upx')}
        self.assertEqual(set(IMAGES), names)
        self.assertEqual((ROOT/"scripts/install-latest.rsc").read_text(encoding='utf-8'), LOADER)
        self.assertIn(':local tag "v0.76b"', LOADER)
        self.assertNotIn('upxInstaller', LOADER)
        self.assertIn('($ids->$key)', LOADER)
        self.assertIn('($sizes->$key)', LOADER)
        self.assertIn('($ids->$image)', LOADER)
        for script in KIT.glob('*.rsc'):
            text = script.read_text(encoding='utf-8')
            self.assertNotRegex(text, r'0\.75b|uvpn(?:Remove)?075')
            if script.name.startswith('0'):
                self.assertIn('uvpnc-0.76b', text)
            for line in text.splitlines():
                if '/tool fetch' not in line:
                    continue
                if script.name == '02-enable-routing.rsc':
                    self.assertIn('url="http://172.31.41.2:9091/api/lab/status" output=user', line)
                else:
                    self.assertIn('check-certificate=yes', line)
        self.assertIn('DELETE-0.76b', (KIT/'04-uninstall.rsc').read_text(encoding='utf-8'))
        ids = dict(re.findall(r'"(universal-vpn-core-[^"]+\.tar)"="([a-f0-9]{64})"', SETUP))
        self.assertEqual(ids, {k:v['image_id'] for k,v in IMAGES.items()})
        sums = {r.split()[1]:r.split()[0] for r in (KIT/'SHA256SUMS').read_text().splitlines()}
        for name, row in IMAGES.items():
            self.assertEqual(sums[name], row['sha256'])
        for path in KIT.iterdir():
            if path.name in sums:
                data = path.read_bytes().replace(b'\r\n', b'\n')
                self.assertEqual(sums[path.name], hashlib.sha256(data).hexdigest(), path.name)

    def test_ram_staging(self):
        def values(text, name):
            return list(map(int,re.findall(r':(?:local|set) '+name+r' (\d+)',text)))
        before = values(LOADER,'required')
        after = values(SETUP,'minimum')
        self.assertEqual(before,[i*MIB for i in [256,320,48,81]])
        self.assertEqual(after,[i*MIB for i in [160,192,47,80]])
        scripts = sum(len(f.read_text(encoding="utf-8").encode()) for f in KIT.glob('0*.rsc'))
        for i,arch in enumerate(('armv7','arm64')):
            size = IMAGES[f'universal-vpn-core-{arch}-upx.tar']['bytes']
            self.assertEqual(size, values(SETUP,'packedBytes')[i])
            self.assertLessEqual(size,32*MIB)
            self.assertGreater(before[i+2]-scripts,after[i+2])
        for script in (LOADER, SETUP):
            self.assertIn(':local ramSlot "uvpn076ram"',script)
        self.assertIn(':set image $staged', SETUP)
        self.assertIn('tmpfs-max-size=48M',LOADER)
        self.assertLess(LOADER.index('[:pick $found 0] != $owned'),LOADER.index('/disk remove $owned'))
        self.assertLess(LOADER.index('and extracting=yes',LOADER.index(':local releaseRam')),LOADER.index('/disk remove $owned'))
        self.assertLess(SETUP.index('image-id] != $digest'), SETUP.index('start-on-boot=yes'))
        self.assertLess(LOADER.index('dst-path=$archive'), LOADER.index('/import file-name='))
        self.assertLess(LOADER.index('/import file-name='), LOADER.index('$releaseRam owned='))
        self.assertLess(LOADER.rindex('$releaseRam owned='),LOADER.index('/container start $instance'))
        self.assertLess(LOADER.index('/container start $instance'),LOADER.index('"/02-enable-routing.rsc"'))

    def test_upx_thresholds(self):
        for text, ram, storage, expected_ram, expected_storage in (
            (LOADER,'downloadRam','required',(96,192),(48,81)),
            (SETUP,'stageRam','minimum',(64,128),(47,80)),
        ):
            block = text.split(':if ($upx) do={', 1)[1].split('\n}', 1)[0]
            default, override = block.split(':if ($arch = "arm64") do={',1)
            arm64, checks = override.split('}',1)
            def value(script, field):
                v, = re.findall(r':(?:local|set) '+field+r' (\d+)',script)
                return int(v)
            self.assertIn('[/system resource get free-memory] < $'+ram+') do={', checks)
            self.assertIn('($'+ram+' / 1048576)', checks)
            self.assertIn('[/system resource get free-hdd-space] >= $'+storage, text)
            self.assertIn('[/disk get $disk free] >= $'+storage, text)
            for i, platform in enumerate(('arm','arm64')):
                branch = default if i == 0 else arm64
                for field,amount in [(ram,expected_ram[i]),(storage,expected_storage[i])]:
                    threshold=value(branch,field)
                    with self.subTest(stage=ram,arch=platform,field=field):
                        self.assertEqual(threshold,amount*MIB)
                        self.assertEqual([amount*MIB+d >= threshold for d in (-1,0,1)],
                                         [False,True,True])
        self.assertIn('[/system resource get free-hdd-space] < 16777216', SETUP)
        self.assertIn('memory-high=unlimited memory-max=unlimited', SETUP)
        self.assertEqual(LOADER.count('get free-memory]'), 1)
        self.assertEqual(SETUP.count('get free-memory]'), 1)
        self.assertGreater(96*MIB-IMAGES['universal-vpn-core-armv7-upx.tar']['bytes'],64*MIB)

    def test_arm32_upx_uses_pinned_setup(self):
        urls = re.findall(r':local armUpxSetup "([^"]+)"', LOADER)
        self.assertEqual(len(urls),1)
        self.assertRegex(urls[0],r'^https://raw\.githubusercontent\.com/golddragon1986-cyber/universal-vpn-core/[0-9a-f]{40}/version/0\.76b/universal-vpn/01-install\.rsc$')
        self.assertEqual(LOADER.count('raw.githubusercontent.com'),1)
        special, regular = LOADER.split(':if ($upx && $arch = "arm" && $key = "01-install.rsc") do={',1)[1].split('} else={',1)
        self.assertIn('url=$armUpxSetup dst-path=$destination check-certificate=yes',special)
        self.assertEqual(re.findall(r':set fileBytes (\d+)',LOADER),[str(len(SETUP.encode()))])
        self.assertIn('($ids->$key)',regular)
        self.assertIn('size] != $fileBytes',regular)
        manual=(KIT/'README.md').read_text(encoding='utf-8')
        self.assertIn(urls[0],manual)
        self.assertIn(hashlib.sha256(SETUP.encode()).hexdigest(),manual)
        for doc in (ROOT/'README.md',KIT/'README.md'):
            self.assertIn('96 МиБ',doc.read_text(encoding='utf-8'))

    def test_pinned_commands(self):
        compat = (ROOT/'scripts/install-from-github.rsc').read_text(encoding='utf-8')
        url = re.search(r'/tool fetch url="([^"]+)"',compat)[1]
        self.assertRegex(url, r'/[0-9a-f]{40}/scripts/install-latest\.rsc$')
        for doc in (ROOT/'README.md',KIT/'README.md'):
            text = doc.read_text(encoding='utf-8')
            for variant in ('plain','upx'):
                self.assertIn('uvpn076Package "'+variant+'"; /tool fetch url="'+url+'"',text)


if __name__ == '__main__':
    unittest.main()
