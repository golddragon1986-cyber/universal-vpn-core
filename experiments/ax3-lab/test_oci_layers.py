"""Offline contracts for the versioned OCI layout, including old archives."""
import copy
import gzip
import io
import json
import tarfile
import tempfile
import unittest
from pathlib import Path

import oci_layers as layers
from build_veth_preview import package, unpack
from veth.hub_images import read_image


def root(panel=b"panel", core=b"core", base=b"base", reverse=False):
    items = {
        "bin/shell": base,
        "mihomo": core,
        "usr/local/bin/uvpnc-lab": panel,
        "usr/local/lib/mihomo-panel/VERSION": panel + b"\n",
        "usr/local/lib/mihomo-panel/THIRD-PARTY-NOTICES.md": b"notices",
    }
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w") as archive:
        for i, key in enumerate(sorted(items, reverse=reverse)):
            m = tarfile.TarInfo(key)
            m.mtime = i
            m.size = len(items[key])
            m.mode = 0o755
            archive.addfile(m, io.BytesIO(items[key]))
    return out.getvalue()


class OCI(unittest.TestCase):
    def hashes(self, **args):
        return [r["sha256"] for _, r in layers.split(root(**args))]

    def test_only_changed_groups_are_repacked(self):
        old = self.hashes()
        self.assertEqual(self.hashes(reverse=True), old)
        for i, role in enumerate(layers.NAMES):
            new = self.hashes(**{role: b"another binary"})
            self.assertEqual([j for j in range(3) if old[j] != new[j]], [i])

    def test_container_layout_roundtrip(self):
        with tempfile.TemporaryDirectory() as folder:
            for multi in (False, True):
                archive = Path(folder) / f"{multi}.tar"
                platform = {"os":"linux","architecture":"arm64"}
                ref = {"platform":platform,"mediaType":"application/vnd.oci.image.manifest.v1+json"}
                index = {"schemaVersion":2,"manifests":[ref]}
                manifest = {"schemaVersion":2,"config":{},"layers":[{"mediaType":layers.MEDIA}]}
                config = dict(platform, created="2026-01-01T00:00:00Z", rootfs={},
                              config={"Labels":{"org.opencontainers.image.version":"1.0b"}})
                parts = [] if multi else None
                ident = package(archive,b'{"imageLayoutVersion":"1.0.0"}',index,manifest,config,root(),layer_info=parts)
                data = archive.read_bytes()
                row = dict(image_id=ident, version="1.0b", platform="linux/arm64",
                           bytes=len(data), sha256=layers.digest(data))
                if multi:
                    row["layers"] = parts
                else:
                    row["layer_sha256"] = manifest["layers"][0]["digest"][7:]
                _, _, blobs = read_image(archive, row)
                self.assertEqual(len(blobs), 4 if multi else 2)
                raw = unpack(data,row)[-1]
                with tarfile.open(fileobj=io.BytesIO(raw)) as t:
                    self.assertEqual(t.extractfile("mihomo").read(),b"core")
                    self.assertEqual(t.extractfile("usr/local/bin/uvpnc-lab").read(),b"panel")
                if multi:
                    for key,value in (("sha256","0"*64),("diff_id","0"*64),("bytes",1),
                                      ("name","base"),("blocks_4k",1234)):
                        bad=copy.deepcopy(row)
                        bad["layers"][2][key]=value
                        with self.assertRaises(ValueError):
                            read_image(archive,bad)
                    bad=copy.deepcopy(row)
                    bad["layers"].reverse()
                    with self.assertRaises(ValueError):
                        unpack(data,bad)

    def test_duplicate_or_wrong_role_is_not_an_overlay(self):
        for name in ("../escape", "/absolute", "etc/.wh.config", "mihomo"):
            buf=io.BytesIO()
            with tarfile.open(fileobj=buf,mode="w") as t:
                t.addfile(tarfile.TarInfo(name))
            with tarfile.open(fileobj=io.BytesIO(buf.getvalue())) as t:
                with self.assertRaises(ValueError):
                    list(layers.members(t,set(),"base"))
        with tarfile.open(fileobj=io.BytesIO(root())) as t:
            with self.assertRaises(ValueError):
                list(layers.members(t,{"mihomo"}))


if __name__=="__main__":
    unittest.main()
