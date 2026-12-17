#!/usr/bin/env python3
"""Rebuild Universal VPN Core 0.77b offline from pinned 0.76b images and trusted panels."""
import argparse
import io
import json
from pathlib import Path
import re
import subprocess
import tarfile
import tempfile

from build_release_076 import CREATED, FLAGS, LIB, pack
from build_veth_preview import (
    ASSETS, IMAGES, PANEL, PLATFORMS, RELEASE_SUMS, STAMP,
    check, layer, package, sha, unpack, verified,
)
from stage_update import check_binary
from veth import render

VERSION = "0.77b"
NOTICES = LIB + "THIRD-PARTY-NOTICES.md"
SCRIPTS = ("01-install.rsc", "02-enable-routing.rsc", "03-disable-routing.rsc", "04-uninstall.rsc")


def panel_inputs(folder, upx):
    """Without UPX, require trusted hashes from an already round-tripped build."""
    if upx is not None:
        upx = upx.resolve(strict=True)
        version = subprocess.check_output([upx, "--version"], text=True).splitlines()[0]
        check(version == "upx 5.3.1", "Expected UPX 5.3.1")
    else:
        pins = json.loads((folder / "panels.json").read_text(encoding="utf-8-sig"))
        check(pins.keys() == PLATFORMS.keys(), "Expected both ARM targets")
    panels = {}
    for arch in PLATFORMS:
        path = folder / f"uvpnc-lab-{arch}"
        if upx is None:
            hashes = pins[arch]
            check(set(hashes) == {"panel_sha256", "packed_panel_sha256"}, "Unexpected panels.json fields")
            plain = verified(path, hashes["panel_sha256"])
        else:
            check(path.is_file() and not path.is_symlink(), f"Not a regular file: {path}")
            plain = path.read_bytes()
        check_binary("panel", plain, arch)
        check(VERSION.encode() in plain and b"0.76b-veth1" not in plain, f"Wrong panel version: {path}")
        packed = (pack(upx, plain) if upx is not None
                  else verified(path.with_suffix(".upx"), hashes["packed_panel_sha256"]))
        check(len(packed) >= 4096 and packed[:7] == plain[:7] and packed[18:20] == plain[18:20]
              and b"UPX!" in packed[:4096], f"Wrong packed ELF target: {path}")
        panels[arch] = plain, packed
    return panels


def image(source, target, old, panels, arch, suffix, revision):
    check(old["platform"] == PLATFORMS[arch] and old["version"] == "0.76b" + suffix, source.name)
    layout, index, manifest, config, raw = unpack(verified(source, old["sha256"]), old)
    plain, packed = panels[arch]
    tag = VERSION + suffix
    prefix = "packed_" if suffix else ""
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as root:
        notices = root.extractfile(NOTICES).read()
    check(notices.count(b"0.76b") == 2, "Expected release name and source URL")
    updates = {
        PANEL: (old[prefix + "panel_sha256"], packed if suffix else plain),
        STAMP: (sha((old["version"] + "\n").encode()), (tag + "\n").encode()),
        NOTICES: (sha(notices), notices.replace(b"0.76b", VERSION.encode())),
    }
    new_raw, fingerprints, sizes = layer(raw, updates)
    del raw
    check(fingerprints["mihomo"][1] == old[prefix + "core_sha256"], "Mihomo checksum mismatch")
    config["config"]["Labels"].update({"org.opencontainers.image.version": tag,
                                       "org.opencontainers.image.revision": revision})
    config["created"] = CREATED
    history, = config["history"]
    history.update(created=CREATED, created_by=history["created_by"].replace("0.76b", tag))
    image_id = package(target, layout, index, manifest, config, new_raw)
    del new_raw
    data = target.read_bytes()
    result = dict(old, base_sha256=old["sha256"], version=tag, image_id=image_id, panel_sha256=sha(plain), sizes=sizes,
                  bytes=len(data), sha256=sha(data))
    if suffix:
        result.update(packed_panel_sha256=sha(packed), upx="upx 5.3.1", upx_flags=FLAGS)
    *actual, output_raw = unpack(data, result)
    check(actual == [layout, index, manifest, config], "Changed OCI configuration")
    _, _, measured = layer(output_raw, updates, fingerprints)
    check(measured == sizes, "Changed image sizes")
    print(target.name, image_id, flush=True)
    return result


def build(base, panels, output, revision, changelog, upx=None, github=False):
    check(not output.exists() and not output.is_symlink(), f"Output already exists: {output}")
    check(re.fullmatch("[0-9a-f]{40}", revision), "Expected full git revision")
    check(render.VERSION == VERSION, "Mismatched VETH templates")
    changes = changelog.read_text(encoding="utf-8-sig")
    check(VERSION in changes, "Mismatched changelog")
    sums = verified(base / "SHA256SUMS", RELEASE_SUMS)
    known = {line[66:]: line[:64] for line in sums.decode().splitlines()}
    info = json.loads(verified(base / "BUILD-INFO.json", known["BUILD-INFO.json"]))
    check(info["version"] == "0.76b" and info["images"].keys() == IMAGES.keys(), "Unexpected release")
    binaries = panel_inputs(panels, upx)
    info.update(version=VERSION, created=CREATED, source_commit=revision)
    output.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        folder = Path(tmp) / VERSION
        folder.mkdir()
        for name in ASSETS:
            (folder / name).write_bytes(verified(base / name, known[name]))
        for name, (arch, suffix) in IMAGES.items():
            item = info["images"][name]
            check(known[name] == item["sha256"], f"Inconsistent base manifest: {name}")
            info["images"][name] = image(base / name, folder / name, item, binaries, arch, suffix, revision)
        (folder / "BUILD-INFO.json").write_bytes((json.dumps(info, indent=2) + "\n").encode())
        (folder / "CHANGELOG.md").write_bytes(changes.encode())
        render.main(folder, github=github)
        check(VERSION in (folder / "README.md").read_text(encoding="utf-8").splitlines()[0], "Wrong README version")
        expected = {*IMAGES, *ASSETS, *SCRIPTS, "README.md", "CHANGELOG.md", "BUILD-INFO.json"}
        if github:
            expected.add("install-latest.rsc")
        check({p.name for p in folder.iterdir()} == expected | {"SHA256SUMS"}, "Unexpected output files")
        checksums = "".join(f"{sha((folder / name).read_bytes())}  {name}\n" for name in sorted(expected))
        check((folder / "SHA256SUMS").read_bytes() == checksums.encode(), "Invalid release checksums")
        check(not output.exists() and not output.is_symlink(), f"Output already exists: {output}")
        folder.rename(output)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for name in ("base", "panels", "output", "changelog"):
        cli.add_argument("--" + name, type=Path, required=True)
    cli.add_argument("--revision", required=True, help="full source commit SHA")
    cli.add_argument("--upx", type=Path, help="use UPX 5.3.1 instead of prepacked panels and panels.json")
    cli.add_argument("--github", action="store_true", help="include install-latest.rsc for the matching release")
    build(**vars(cli.parse_args()))
