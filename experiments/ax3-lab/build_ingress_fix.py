#!/usr/bin/env python3
"""Build a local ingress test kit from one family of verified 0.9b images."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile

from build_release_076 import pack
from build_veth_preview import PANEL, check, layer, package, sha, unpack, verified
from veth import render as installer

HERE = Path(__file__).resolve().parent
PATCH = "mihomo-redirect-halfclose.patch"
ARCH = {"armv7": (1, 40), "arm64": (2, 183), "amd64": (2, 62), "386": (1, 3)}


def binary(inputs, name, arch, upx, packed):
    path = inputs / f"{name}-{arch}"
    src = path.read_bytes()
    marker = b"published_vpn_endpoints" if name == "uvpnc-lab" else b"uvpnc-redir-halfclose30-v1"
    cls, machine = ARCH[arch]
    check(marker in src and src[:7] == b"\x7fELF" + bytes([cls, 1, 1])
          and src[18:20] == bytes([machine, 0]), "Wrong target or build " + str(path))
    if not packed:
        return src
    cached = path.with_suffix(".upx")
    if not cached.exists():
        return pack(upx, src)
    data = cached.read_bytes()
    with tempfile.TemporaryDirectory() as tmp:
        (Path(tmp) / "packed").write_bytes(data)
        subprocess.run([upx, "-q", "-d", "-o", "restored", "packed"], cwd=tmp,
                       check=True, stdout=subprocess.DEVNULL)
        check((Path(tmp) / "restored").read_bytes() == src, "Wrong UPX contents")
    return data


def build(base, inputs, output, revision, upx):
    check(re.fullmatch(r"[a-f0-9]{40}", revision) and not output.exists(), "Use a new folder and full commit ID")
    upx = upx.resolve()
    check(subprocess.check_output([upx, "--version"], text=True).splitlines()[0] == "upx 5.3.1", "UPX version")
    sums = {line[66:]: line[:64] for line in (base / "SHA256SUMS").read_text().splitlines()}
    info = json.loads(verified(base / "BUILD-INFO.json", sums["BUILD-INFO.json"]))
    pc = "universal-vpn-core-amd64.tar" in info["images"]
    installer.validate_images(info, "0.9b", pc=pc)
    if not pc:
        check((base / "SHA256SUMS").read_bytes() ==
              (HERE.parents[1] / "version/0.9b/universal-vpn/SHA256SUMS").read_bytes(), "ARM release mismatch")
    output.mkdir(parents=True)
    info.update(source_commit=revision, build="0.9b-ingress1", component_updates=False,
                clean_install_required=True, redirect_idle_seconds=30, redirect_patch=PATCH)
    for k in ("upgrade_from", "created", "base_version"):
        info.pop(k, None)
    for name in ("LICENSE.mihomo", "LICENSE.zstd", "mihomo-meter-groups.patch",
                 "mihomo-v1.19.35-uvpnc-source.tar.gz"):
        (output / name).write_bytes(verified(base / name, sums[name]))
    (output / PATCH).write_bytes((HERE.parents[1] / "patches" / PATCH).read_bytes().replace(b"\r\n", b"\n"))
    for name, row in info["images"].items():
        arch = name.split("-")[3].split(".")[0]
        packed = name.endswith("-upx.tar")
        prefix = "packed_" if packed else ""
        check(sums[name] == row["sha256"], "Unexpected base")
        layout, index, manifest, config, raw = unpack(verified(base / name, row["sha256"]), row)
        old_id = row["image_id"]
        updates = {}
        for file, key, member in [("mihomo", "core", "mihomo"), ("uvpnc-lab", "panel", PANEL)]:
            data = binary(inputs, file, arch, upx, packed)
            updates[member] = (row[prefix + key + "_sha256"], data)
            row[prefix + key + "_sha256"] = sha(data)
            row[key + "_sha256"] = sha((inputs / (file+"-"+arch)).read_bytes())
        payload, original, sizes = layer(raw, updates)
        config["config"]["Labels"].update({"org.opencontainers.image.revision": revision,
                                         "io.uvpnc.build": info["build"]})
        target = output / name
        ident = package(target, layout, index, manifest, config, payload)
        data = target.read_bytes()
        row.update(source_image_id=old_id, base_sha256=row["sha256"], image_id=ident,
                   layer_sha256=manifest["layers"][0]["digest"][7:],
                   bytes=len(data), sha256=sha(data), sizes=sizes, rootfs_bytes=len(payload))
        copy = unpack(data, row)[-1]
        check(copy == payload, "Layer changed")
        layer(copy, updates, original)
        print(name, len(data), ident, flush=True)
    for name, data in installer.render(info, "0.9b", pc=pc).items():
        if name != "install-latest.rsc":
            (output / name).write_bytes(data)
    (output / "BUILD-INFO.json").write_bytes((json.dumps(info, indent=2)+"\n").encode())
    (output / "README.md").write_bytes((HERE / "INGRESS-TEST.md").read_bytes().replace(b"\r\n", b"\n"))
    (output / "SHA256SUMS").write_bytes("".join(
        f"{sha(path.read_bytes())}  {path.name}\n" for path in sorted(output.iterdir())
        if path.is_file() and path.name != "SHA256SUMS").encode())


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("base", "inputs", "output", "upx"):
        cli.add_argument("--"+key, type=Path, required=True)
    cli.add_argument("--revision", required=True)
    build(**vars(cli.parse_args()))
