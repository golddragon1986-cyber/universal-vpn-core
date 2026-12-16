"""Static contract for the installer, handoff and recovery path. No network."""
import re
import unittest
from pathlib import Path
from render import render, VERSION, HERE

def data():
    entries = {}
    for arch in ('armv7','arm64'):
        for upx in ('','-upx'):
            i=len(entries)+1
            entries[f'universal-vpn-core-{arch}{upx}.tar']={'bytes':18_000_000+i,'image_id':str(i)*64}
    return {'version':VERSION,'images':entries}

class Installer(unittest.TestCase):
    def setUp(self):
        self.info=data()
        self.files={k:b.decode() for k,b in render(self.info).items()}
        self.setup=self.files['01-install.rsc']
        self.loader=self.files['install-latest.rsc']
        self.worker=self.setup.split('/system script add name=uvpn-main-veth-change',1)[1]

    def test_interactive_conflict_precedes_changes(self):
        for script,first in [(self.loader,'/tool fetch'),(self.setup,'/file add name=$marker')]:
            self.assertLess(script.index(':while (($vResult->"ok") != true)'),script.index(first))
            self.assertEqual(script.count('[:terminal/ask'),2)
            self.assertIn(':if ($vQuiet)',script)
            self.assertLess(script.index(':set uvpnVethAddress\n'),script.index('[:terminal/ask'))
            self.assertIn('172.31.41.2/24',script)
            self.assertNotIn(':parse ',script)
        self.assertIn(':set uvpnVethAddress $vCidr',self.loader)
        self.assertIn(':set uvpnVethGateway $vGw',self.loader)
        self.assertNotIn('armUpxSetup',self.loader)
        for path in ('/ip route','/interface veth','/ip arp','/ip pool','/ip address','/ip dhcp-server lease','/ip dns'):
            self.assertIn(path,(HERE/'validate.rsc').read_text())

    def test_bundle_and_dynamic_addresses(self):
        for name,row in self.info['images'].items():
            self.assertIn('"'+name+'"="'+row['image_id']+'"',self.setup)
            if '-upx' in name:self.assertIn('packedBytes '+str(row['bytes']),self.setup)
        for name,script in self.files.items():
            self.assertLess(len(script),65535)
            self.assertNotIn('#@',script)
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
        for key,bad in [('image_id','not-a-hash'),('bytes',40*1024*1024)]:
            info=data()
            info['images']['universal-vpn-core-armv7-upx.tar'][key]=bad
            with self.assertRaises(ValueError):render(info)
        for arg in ({'version':'0.76b'}, {'version':VERSION,'images':{}}):
            with self.assertRaises(ValueError):render(arg)

if __name__=='__main__':unittest.main()
