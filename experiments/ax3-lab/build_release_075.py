#!/usr/bin/env python3
"""Build a clean set of native 0.75b RouterOS images from verified inputs."""
import argparse
import json
import tarfile
import tempfile
from pathlib import Path

from build_panel import HERE, TARGETS, assemble, read_blob, sha

VERSION = "0.75b"
REVISION = "1c881ac8a68bf42b8819a85e4a10c24394c6ce13"
CREATED = "2026-12-14T13:30:05Z"
MIHOMO = "v1.19.35"
UPSTREAM = "af0c8cd6fe314e01cad8bb6bfbe3df717262a1a0"
PINS = {
    "armv7": ("8872916e927804ec691c9a18864f20fd460419caeccb971b4dbd7a3294d237cb",
              "ab3c885aea8191afeaba7777e2d0e8c6a48722f5bc810269dc9fe054d8bf757d"),
    "arm64": ("5e5ddb1f39a7e0a4341b2750456a482413d14197f60f42f1469caad2a611b902",
              "653354fa461d1c6aad7bb669aeb98b3ddebe43817594951557b870521d10036c"),
}
NOTICE = b"""Universal VPN Core 0.75b
Alpine Linux (see the APK database for package licenses)
Mihomo v1.19.35, modified (GPLv3, see /usr/share/LICENSE.mihomo)
Source and build instructions: https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.75b
Zstandard (BSD):
"""


def build(base, cores, license_path, upx, output):
    if output.exists():
        raise FileExistsError(output)
    license_text = license_path.read_bytes().replace(b"\r\n", b"\n")
    if b"GNU GENERAL PUBLIC LICENSE" not in license_text or b"Version 3" not in license_text:
        raise ValueError("Missing Mihomo GPLv3 license")
    info = {"version": VERSION, "source_commit": REVISION, "created": CREATED,
            "mihomo": MIHOMO, "mihomo_revision": UPSTREAM, "additional_clients": [],
            "clean_install_required": True, "images": {}}
    output.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        folder = Path(tmp) / VERSION
        folder.mkdir()
        for arch, (panel_hash, core_hash) in PINS.items():
            stem = f"universal-vpn-core-{arch}"
            for packed in (False, True):
                suffix = "-upx" if packed else ""
                target = folder / f"{stem}{suffix}.tar"
                release = dict(version=VERSION + suffix, revision=REVISION, created=CREATED,
                               core_sha256=core_hash, panel_sha256=panel_hash, license=license_text,
                               notices=NOTICE + (HERE / "LICENSE.zstd").read_bytes())
                result = assemble(base / f"{stem}.tar", target, native=True, arch=arch, release=release,
                                  mihomo=cores / f"mihomo-{arch}", upx=upx.resolve() if packed else None)
                with tarfile.open(target) as tar:
                    ref, = json.load(tar.extractfile("index.json"))["manifests"]
                    manifest = json.loads(read_blob(tar, ref))
                    image_id = manifest["config"]["digest"].removeprefix("sha256:")
                item = dict(platform=TARGETS[arch].platform, version=release["version"], image_id=image_id,
                            bytes=target.stat().st_size, sha256=result["sha256"],
                            base_sha256=TARGETS[arch].base_hash, panel_sha256=panel_hash, core_sha256=core_hash)
                if packed:
                    for key in ("upx", "upx_flags", "packed_core_sha256", "packed_panel_sha256"):
                        item[key] = result[key]
                info["images"][target.name] = item
                print(target.name, image_id, flush=True)
        (folder / "BUILD-INFO.json").write_bytes((json.dumps(info, indent=2) + "\n").encode())
        folder.rename(output)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for name in ("base", "cores", "license_path", "upx", "output"):
        cli.add_argument(name, type=Path)
    build(**vars(cli.parse_args()))
