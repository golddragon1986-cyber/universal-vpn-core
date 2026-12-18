"""Fault-injection tests for the coordinator, without SSH or production data."""
import copy
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import upgrade
from router import MARKER, Refused, VETH, sha
from upgrade import Migration, OLD, NEW, TRAFFIC, kit_files

TAR = "universal-vpn-core-arm64.tar"
BASE = "usb1-part1/universal-vpn"
ACTIVE = "native/active.json"


class Kit:
    def __init__(self, ver):
        self.version = ver
        self.scripts = {name: (name + ver).encode() for name in upgrade.releases.SCRIPTS}
        self.sums = {TAR: sha(ver.encode())}
        self.images = {TAR: dict(version=ver, image_id=ver, sha256=self.sums[TAR],
                                 bytes=8, sizes={"blocks_4k": 1})}

    def archive(self, name):
        return SimpleNamespace(read_bytes=lambda: self.version.encode())


class Lab:
    host = '192.0.2.1'
    base = BASE
    point = None

    def __init__(self, kit):
        self.sf = self
        self.disk = {BASE+'/'+k: v for k,v in kit_files(kit).items()}
        self.disk[BASE+'/'+TAR] = OLD.encode()
        self.original = copy.deepcopy(self.disk)
        self.files = {ACTIVE: json.dumps(dict(id='base', channel='DIRECT', modules={})).encode(),
                      TRAFFIC: b'{"clients":{"example":{"download":120,"upload":23}}}'}
        self.row = {'image-id':OLD, 'root-dir':BASE+'/rootfs', 'interface':VETH, 'mountlists':'uvpn-main',
                    'envlists':'uvpn-main', 'start-on-boot':'true','running':'true','stopped':'','comment':'','extracting':''}
        self.stops = 0

    def fail(self, where):
        if self.point == where:
            self.point = None
            raise ConnectionError()

    def connect(self): pass
    def guard(self): pass
    def identity(self): return 'lab'
    def space(self): return 1024**3
    def info(self): return copy.deepcopy(self.row)

    def exists(self, path):
        return path in self.disk or path.removeprefix(BASE+'/data/') in self.files

    def read(self, path, *args):
        if path.startswith(BASE+'/data/'):
            return self.files[path.removeprefix(BASE+'/data/')]
        return self.disk[path]

    def put(self, path, content):
        assert not self.exists(path)
        if path.startswith(BASE+'/data/'):
            self.files[path.removeprefix(BASE+'/data/')] = content
        else:
            self.disk[path] = content

    def mkdir(self, path):
        self.put(path, None)

    def rename(self, old, new):
        assert not self.exists(new)
        for k in list(self.disk):
            if k == old or k.startswith(old+'/'):
                self.disk[new+k[len(old):]] = self.disk.pop(k)
        if new.endswith('/committed'):
            self.fail('commit-reply')
        if new.endswith('/prior-'+MARKER):
            self.fail('marker')
        if new.endswith('/prior.tar'):
            self.fail('archive')

    def rmdir(self, path):
        assert not any(n.startswith(path+'/') for n in self.disk)
        del self.disk[path]

    def remove(self, path):
        if path.startswith(BASE+'/data/'):
            del self.files[path.removeprefix(BASE+'/data/')]
        elif path in self.disk:
            del self.disk[path]
        else:
            assert self.row['image-id'] == path and self.row['stopped']=='true'
            self.row = None
            self.fail('removed')

    def volume(self):
        self.fail('cold-copy')
        return self.files.copy(), ['native']

    def stop(self, image):
        self.stops += 1
        self.row.update(running='', stopped='true')

    def start(self, image, boot):
        assert self.row['image-id'] == image
        self.row.update({'running':'true','stopped':'','start-on-boot':str(boot).lower()})

    def add(self,path,image,options,tx):
        assert not self.row
        self.fail('extract')
        self.row = dict(options)
        self.row['image-id'] = image['image_id']
        assert self.disk[path] == self.row['image-id'].encode()
        self.row['start-on-boot'] = 'false'
        if self.point=='candidate':
            self.files[ACTIVE] = b'{}'
            self.fail('candidate')

    def wait(self, test, seconds):
        assert test(self.row)
        return self.row


class Job(Migration):
    def validate(self,version,before=None):
        assert self.r.row['image-id']==version
        return self.r.get('native/status')

    def healthy(self,version,before):
        self.validate(version,before)
        if before:
            upgrade.state.verify(before, upgrade.state.snapshot(self.files()))

    def dns(self): pass


class TransactionTests(unittest.TestCase):
    def setUp(self):
        kits = {v:Kit(v) for v in (OLD,NEW)}
        self.r = r = Lab(kits[OLD])
        self.orig = r.files.copy()
        r.get=lambda _:dict(veth=dict(cidr='192.0.2.2/24'),traffic=json.loads(self.orig[TRAFFIC]))
        self.job = Job(r,kits,Path('unused'),'test')
        def write(path,password,meta,files,**kwargs):
            self.backup=copy.deepcopy((meta,files))
        for mock in (patch.object(upgrade.vault,'write',write),
                     patch.object(upgrade.vault,'read',lambda *_:copy.deepcopy(self.backup)),
                     patch.object(upgrade,'log',lambda *_:None)):
            mock.start()
            self.addCleanup(mock.stop)

    def restored(self):
        self.assertEqual(self.r.disk,self.r.original)
        self.assertEqual(self.r.files,self.orig)
        self.assertEqual(self.r.row['image-id'],OLD)
        self.assertEqual(self.r.row['start-on-boot'],'true')

    def test_abort_during_cutover(self):
        for point in ['cold-copy','archive','removed','extract','candidate','marker']:
            with self.subTest(point=point):
                self.r.point=point
                with self.assertRaisesRegex(Refused, 'восстановлена'):
                    self.job.apply()
                self.restored()

    def test_commit_reply_lost(self):
        self.r.point='commit-reply'
        self.job.apply()
        self.assertEqual(self.r.row['image-id'],NEW)
        self.assertEqual(self.r.disk[BASE+'/'+TAR],NEW.encode())
        self.job.check_kit(NEW)

    def test_rehearsal(self):
        self.job.apply(rehearsal=True)
        self.restored()

    def test_modified_script_never_stops_source(self):
        self.r.disk[BASE+'/04-uninstall.rsc']=b'edited'
        with self.assertRaises(Refused):
            self.job.apply()
        self.assertEqual(self.r.stops,0)


if __name__ == '__main__':
    unittest.main()
