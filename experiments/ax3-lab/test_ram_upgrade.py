"""Static safety assertions for the RouterOS terminal adapter."""
import unittest
import build_ram_upgrade as bridge


class TerminalUpgrade(unittest.TestCase):
    def setUp(self):
        self.body = bridge.render()

    def test_pinned_input_images(self):
        self.assertEqual(self.body.count(':set uxNew "'), 8)
        self.assertNotIn("rootfs-redir83", self.body)
        self.assertNotIn("@", self.body)
        self.assertNotIn("repull", self.body)
        self.assertNotIn("/system scheduler", self.body)
        self.assertNotIn("/system device-mode update", self.body)
        for previous in bridge.OLD:
            for arch in ("arm64", "armv7"):
                for suffix in ("", "-upx"):
                    filename = f"universal-vpn-core-{arch}{suffix}.tar"
                    old = bridge.release(previous)[filename]
                    new = bridge.release(bridge.VERSION)[filename]
                    start = self.body.index(f'($uxOld="{old["image_id"]}"')
                    row = self.body[start:self.body.index("\n}", start)]
                    self.assertIn(new["image_id"], row)
                    self.assertIn(f":set uxTargetBlocks {new['sizes']['blocks_4k']}", row)
                    self.assertIn(f"0.92b-{arch}{suffix}", row)
                    minimum = 160 if not suffix else (144 if arch=="arm64" else 128)
                    self.assertIn(f":set uxNeed {minimum * 1048576}", row)

    def test_order_and_rollback(self):
        sequence = [
            "Check only.", "/disk add type=tmpfs", "$uxStop item=$uxOriginal",
            "not enough RAM after stop", "/container save $uxOriginal",
            "root-dir=uvpn-upgrade/verify", "snapshot verification failed",
            "$uxTargetBlocks>$uxBlocks", "$uxRemove item=$uxProbe",
            "tmpdir=uvpn-upgrade", "$uxRemove item=$uxOriginal",
            "remote-image=$uxImage", "image digest mismatch", "unexpected disk usage",
            "/container start $uxCurrent", "startup not confirmed",
            "image confirmed", "restore blocked", "bad restored image",
            "old panel not confirmed", "previous system confirmed", "$uxCleanup diskId=",
        ]
        where = [self.body.index(x) for x in sequence]
        self.assertEqual(where,sorted(where))
        self.assertNotIn("/file remove",self.body)
        self.assertIn('if ([:typeof $uxRam]="id" && !$uxKeep)',self.body)
        self.assertIn('[:pick $ids 0]!=$diskId',self.body)
        self.assertIn("fetch for a local health check",self.body)

if __name__ == "__main__":
    unittest.main()
