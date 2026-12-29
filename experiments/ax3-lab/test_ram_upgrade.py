"""Safety checks for the RouterOS adapter and an isolated CHR budget fixture."""
import unittest
from unittest.mock import patch
import build_ram_upgrade as bridge


def snapshot_growth_fixture():
    """Render only the RAM worker's disk arithmetic with synthetic free-space readings."""
    worker = bridge.render()
    def part(start, end):
        begin = worker.index(start)
        return worker[begin:worker.index(end, begin)]

    estimate = part(':local uxGrowth 0', '$uxRemove item=$uxProbe')
    guard = part(':set uxStep "snapshot growth"', ':set uxTmpTouched true')
    final = part(':set uxRequired ($uxFreeStart - $uxGrowth', ':set uxStep "switch"')
    # Each row contains source allocation, target allocation, free bytes
    # before deletion and after installation, and the expected stopping point.
    cases = [
        (70713344, 70852608, 1187840, 1048576, "ok"),  # armv7 Full 0.92b -> 0.93b
        (70713344, 70852608, 1187839, 1048576, "before"),
        (70713344, 70852608, 1187840, 1048575, "after"),
        (70852608, 70713344, 1048575, 1048576, "before"),
        (70852608, 70713344, 1048576, 1048576, "ok"),
        (70852608, 70852608, 1048576, 1048576, "ok"),
        (33554432, 34603008, 4194304, 3080192, "ok"),
        (33554432, 34603008, 4194304, 3080191, "after"),
        (33554432, 34603008, 4194304, 2097152, "after"),
        (33554432, 34603008, '"unknown"', 1048576, "before"),
        (33554432, 34603008, 4194304, '"unknown"', "after"),
    ]
    rows = ";\n".join(f'{{{a};{b};{c};{d};"{e}"}}' for a, b, c, d, e in cases)
    return '''{
:local uxCases 0
:foreach uxCase in={
''' + rows + '''
} do={
    :local uxBlocks ($uxCase->0)
    :local uxTargetBlocks ($uxCase->1)
    :local uxStep ""
    :local uxReason ""
    :local uxNeed 0
    :local uxFreeStart 0
    :local uxFaultFree 0
    :local uxRequired 0
    :local uxStage "before"
    :onerror uxFailure in={
''' + estimate + guard.replace("[$uxFree path=$uxRoot]", "($uxCase->2)") + '''
        :set uxStage "after"
''' + final.replace("[$uxFree path=$uxRoot]", "($uxCase->3)").replace(":delay 1s", "") + '''
        :set uxStage "ok"
    } do={
        :if ($uxStage="before" && ($uxReason!="disk" || $uxStep!="snapshot growth")) do={:error "bad disk reason"}
    }
    :if ($uxStage!=($uxCase->4)) do={:error ("wrong budget case " . $uxCases)}
    :set uxCases ($uxCases+1)
}
:put ("GROWTH-OK=" . $uxCases)
}
'''


class TerminalUpgrade(unittest.TestCase):
    def setUp(self):
        self.body = bridge.render()

    def test_snapshot_growth_boundaries(self):
        fixture = snapshot_growth_fixture()
        self.assertNotIn("/container", fixture)
        self.assertNotIn("$uxFree path", fixture)
        self.assertNotIn("/disk", fixture)
        self.assertIn("($uxTargetBlocks - $uxBlocks)", fixture)
        self.assertEqual(self.body.count(":local uxGrowth 0"), 1)
        self.assertEqual(self.body.count(":set uxGrowth "), 1)
        self.assertNotIn("uxGrowth", bridge.render(usb=True))
        order = ["unknown snapshot capacity", "unknown snapshot usage", "$uxMatches<2",
                 "snapshot verification failed", ":local uxGrowth 0",
                 ":set uxRequired (1048576 + $uxGrowth)", 'uxReason "disk"',
                 "unknown source disk space", "insufficient disk space for image growth",
                 "$uxRemove item=$uxOriginal", "image digest mismatch",
                 "($uxFreeStart - $uxGrowth - 65536)", "($uxRequired<1048576)",
                 "unknown remaining disk space", "unexpected disk usage", "/container start $uxCurrent"]
        pos = [self.body.index(s) for s in order]
        self.assertEqual(pos, sorted(pos))

    def test_growth_is_measured_not_capped_by_the_terminal_builder(self):
        original = bridge.manifest
        target = original(bridge.VERSION)
        image = target["images"]["universal-vpn-core-armv7.tar"]
        image["sizes"]["blocks_4k"] += 1048576
        with patch.object(bridge, "manifest", side_effect=lambda v:
                          target if v == bridge.VERSION else original(v)):
            body = bridge.render(source="0.92b")
        self.assertIn(f':set uxTargetBlocks {image["sizes"]["blocks_4k"]}', body)
        self.assertIn(':set uxGrowth ($uxTargetBlocks - $uxBlocks)', body)

    def test_explicit_transition_matrix(self):
        versions = (*bridge.OLD, bridge.VERSION)
        total = 0
        for source in versions:
            for target in versions:
                if source == target:
                    with self.assertRaises(ValueError):
                        bridge.render(source=source, target=target, usb=True)
                    continue
                for internal in (True, False):
                    body = bridge.render(source=source, target=target, internal=internal, usb=not internal)
                    self.assertNotIn("@", body)
                    self.assertNotIn("expected=(", body)
                    self.assertIn(f'version="{target}" digest=$uxNew', body)
                    self.assertIn("version=$uxFrom digest=$uxOld", body)
                    self.assertIn("uvpnInternalConfirm" if internal else "uvpnUsbConfirm", body)
                    direction = "DOWNGRADE" if bridge.version_key(source) > bridge.version_key(target) else "UPDATE"
                    self.assertIn(f'{direction}-{target}', body)
                    if target in ("0.9b", "0.91b"):
                        self.assertIn(f'"/tags/v{target}"', body)
                        self.assertIn("file=$uxTar", body)
                        self.assertNotIn("remote-image=", body)
                        self.assertNotIn("[:resolve domain-name=", body)
                    for key in bridge.release(source).keys() & bridge.release(target).keys():
                        old = bridge.release(source)[key]["image_id"]
                        new = bridge.release(target)[key]["image_id"]
                        self.assertIn(new, body.split(old, 1)[1].split("\n}", 1)[0])
                        total += 1
        self.assertEqual(total, 144)

    def test_manual_github_and_invalid_transitions(self):
        body = bridge.render(usb=True, archive=True, target="0.93b", source="0.92b")
        self.assertIn("Accept: application/octet-stream",body)
        self.assertLess(body.index("size]!=$uxTarSize"),body.index("$uxStop item=$uxOriginal"))
        for target in ["../0.93b", "0.83b", "v0.92b", '0.92b";/system reboot']:
            with self.assertRaises(ValueError):
                bridge.render(usb=True, target=target)
        with self.assertRaises(ValueError):
            bridge.render(source="0.93b",target="0.91b")

    def test_one_menu_validates_target_and_consumes_consent(self):
        body = bridge.render(menu=tuple(bridge.CONTRACT["historical"]))
        self.assertLess(len(body), 60000)
        self.assertEqual(body.count('&& $uxArch="'), 28)
        self.assertEqual(body.count(':if ($uxWant="'), 28)
        self.assertEqual(body.count("/container add"), 1)
        self.assertIn('($uxConsent=$uxToken)', body)
        self.assertIn('($uxFrom . "-to-" . $uxTarget)', body)
        self.assertIn('version=$uxTarget digest=$uxNew',body)
        self.assertIn('"/tags/v" . $uxTarget', body)
        self.assertNotIn('"/tags/v" . $uxWant', body)
        positions=[body.index(step) for step in (":set uvpnMenuConfirm","List only.","Check only.",
                   "/disk add","file=$uxTar","digest=$uxNew","$uxStop item=$uxOriginal")]
        self.assertEqual(positions,sorted(positions))
        with self.assertRaises(ValueError):
            bridge.render(menu=["0.93b","0.93b"])

    def test_usb_all_architectures_and_variants(self):
        body = bridge.render(usb=True)
        self.assertNotIn("@",body)
        self.assertNotIn("/container save",body)
        self.assertNotIn("/system scheduler",body)
        self.assertEqual(body.count("/file remove"),1)
        self.assertLess(body.index('image confirmed'),body.index('/file remove $orphan'))
        self.assertLess(body.index('$uxRemove item=$uxOriginal'),body.index('/file remove $orphan'))
        self.assertIn('[/container layers find where name=$key and layer-dir=$uxLayerDir]',body)
        self.assertIn('type="container store"',body)
        self.assertIn('unmanaged layer directory',body)
        self.assertNotIn('/file remove',body[body.index('} do={\n    :set uxReason "switch"'):])
        self.assertIn("uvpnUsbConfirm",body)
        self.assertIn('[/disk get $vol parent]',body)
        self.assertIn('[/disk get $hw interface]]~"^USB"',body)
        self.assertIn('[/disk get $vol mount-read-only]!=false',body)
        self.assertEqual(body.count(':set uxNew "'),20)
        for arch in ("armv7","arm64","386","amd64"):
            for suffix in ("","-upx"):
                key = f"universal-vpn-core-{arch}{suffix}.tar"
                old = bridge.release("0.91b")[key]
                new = bridge.release("0.93b")[key]
                block = body.split(old["image_id"],1)[1].split("\n}",1)[0]
                self.assertIn(new["image_id"],block)
                self.assertIn(f"0.93b-{arch}{suffix}",block)
                size = new["bytes"] + new["sizes"]["blocks_4k"] + 16 * 1048576
                self.assertIn(f":set uxNeed {size}",block)
        order = ["USB changed before download", "tmpdir=$uxScratch",
                 "remote-image=$uxImage","verify new USB image","$uxStop item=$uxOriginal",
                 "name=$uxPrior","/container start $uxCurrent","startup not confirmed",
                 "image confirmed","$uxRemove item=$uxOriginal",
                 "/container start $uxOriginal","previous system confirmed",
                 "$uxRemove item=$uxCurrent"]
        # A failed, inactive download may also be removed between attempts.
        positions=[body.index(step) for step in order[:-1]]+[body.rindex(order[-1])]
        self.assertIn('[/container get $uxCurrent "download/extract failed"]!=true',body)
        self.assertIn(':for uxTry from=1 to=3',body)
        self.assertIn('image-update.txt',body)
        self.assertIn('at least 5 minutes',body)
        self.assertEqual(positions,sorted(positions))

    def test_stream_guards_and_recovery(self):
        name = "universal-vpn-core-armv7.tar"
        previous, current = [bridge.release(version)[name] for version in ("0.91b", "0.93b")]
        stream = dict(source=previous["image_id"], target=current["image_id"], build="0.93b",
                      old_layer=previous["layer_sha256"], helper="a"*64, seed="b"*64)
        body = bridge.render(stream)
        self.assertNotIn("uxGrowth", body)
        steps = ["Check only.", "/container save $uxOriginal", "untrusted verifier",
                 "invalid verification receipt", "$uxRemove item=$uxOriginal",
                 "old space not released",
                 "wrong seed", "incomplete stream", "unexpected disk usage", "startup not confirmed",
                 "bad restored image", "old panel not confirmed", "previous system confirmed",
                 "/container mounts remove $m", "$uxCleanup diskId="]
        where = [body.index(step) for step in steps]
        self.assertEqual(where,sorted(where))
        self.assertNotIn("/file remove",body)
        self.assertLess(body.index("cached source requires side-by-side update"),body.index("$uxStop item=$uxOriginal"))
        for s in ("@", "remote-image=$uxImage", "repull", "/system scheduler", "/system device-mode update"):
            self.assertNotIn(s,body)
        for s in (":local uxNeed 83886080", "tmpfs-max-size=67108864", "dst=/cache mode=ro",
                  "mountlists=uvpn-stream-write", ":local uxAllowed"):
            self.assertIn(s,body)
        with self.assertRaises(ValueError):
            bridge.render(dict(stream,helper='";/system reboot'))

    def test_stream_platform_locks_and_upx_startup(self):
        for arch in ("armv7","arm64","386","amd64"):
            for suffix in ("","-upx"):
                variant = arch+suffix
                name = f"universal-vpn-core-{variant}.tar"
                old, new = (bridge.release(v)[name] for v in ("0.91b", "0.93b"))
                desc = dict(source=old["image_id"], target=new["image_id"], build="0.93b",
                            old_layer=old["layer_sha256"], helper="a"*64, seed="b"*64,platform=variant)
                body=bridge.render(desc)
                launch = {"armv7":100,"arm64":120,"386":256,"amd64":256}[arch] if suffix else 0
                self.assertIn(f":local uxLaunch {launch*1048576}",body)
                self.assertIn(f":local uxNeed {max(80,launch+40)*1048576}",body)
                self.assertIn(f'uxPlatform!="{arch}"',body)
                self.assertIn(f'0.93b-stream-{variant}',body)
                self.assertIn('cmd=/usr/local/bin/'+("pc-ingress.sh" if arch in ("386","amd64") else "native-entrypoint.sh"),body)
                self.assertLess(body.index('UPX launch reserve insufficient before switch'),
                                body.index('$uxRemove item=$uxOriginal'))
                self.assertNotIn('@',body)
                with self.assertRaises(ValueError):
                    bridge.render(dict(desc,platform='amd64' if arch!='amd64' else 'arm64'))

    def test_pinned_input_images(self):
        self.assertEqual(self.body.count(':set uxNew "'), 12)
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
                    self.assertIn(f"0.93b-{arch}{suffix}", row)
                    minimum = 160 if not suffix else (160 if arch=="arm64" else 140)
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
