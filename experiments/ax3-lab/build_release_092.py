#!/usr/bin/env python3
"""Build a compatible REDIRECT release from a verified 0.91b base.

Use a new output directory. Add release documentation, then run veth/render.py
with --github on the completed kit to generate scripts and SHA256SUMS.
Before publishing run verify_update_kit.py on the finalized directory.
"""
import argparse
import io
import json
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

from build_nand_preview import GCFLAGS, SUMS
from update_contract import CONTRACT, ContractError, check_image, version_key
from verify_update_kit import verify_kit
from build_release_091 import (
    ABI, CORE_INFO, CREATED, FLAGS, IMAGES, MIHOMO, PLATFORMS, REDIRECT_ABI,
    SOURCE, SOURCE_HASH, check, image, programs, regular, sha, sums, verified,
)

VERSION = "0.92b"


def encode(value):
    return (json.dumps(value, indent=2, ensure_ascii=False) + "\n").encode()


def core_assets(base, pins, inputs):
    original = verified(base / SOURCE, SOURCE_HASH)
    meta = json.loads(verified(base / CORE_INFO, pins[CORE_INFO]))
    check(meta["version"] == MIHOMO and meta["upx_flags"] == FLAGS and
          meta["tags"] == "with_gvisor,no_naive", "Wrong core configuration")
    meta.pop("checks", None)
    meta.update(gcflags=GCFLAGS, variants={})
    expected = []
    for arch in PLATFORMS:
        for ext, suffix in (("", ""), (".upx", "-upx")):
            name = "mihomo-" + arch + ext
            body = regular(inputs / name)
            digest = sha(body)
            expected.append(f"{digest}  {name}\n")
            meta["variants"][arch + suffix] = {"bytes": len(body), "sha256": digest}
    data = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(original)) as src, zipfile.ZipFile(data, "w") as out:
        check(src.testzip() is None, "Damaged source archive")
        command = src.read("rebuild.sh").decode()
        check(command.count("-trimpath -ldflags") == 1, "Unknown Go command")
        command = command.replace("-trimpath -ldflags", "-trimpath " + " ".join(GCFLAGS) + " -ldflags")
        updates = {"rebuild.sh": command.encode(), "BUILD-INFO.json": encode(meta),
                   "EXPECTED-SHA256SUMS": "".join(expected).encode()}
        for entry in src.infolist():
            content = src.read(entry)
            out.writestr(entry, updates.get(entry.filename, content))
    with zipfile.ZipFile(io.BytesIO(data.getvalue())) as out:
        check(out.testzip() is None and all(out.read(k) == v for k, v in updates.items()),
              "Incomplete source archive")
        check(out.read("LICENSE") == verified(base / "LICENSE.mihomo", pins["LICENSE.mihomo"]),
              "License disagreement")
    return meta, data.getvalue()


def build(base, inputs, output, revision, upx, release=VERSION):
    check(release in (VERSION, "0.93b") or version_key(release) > version_key("0.93b"),
          "Unsupported image version")
    check(re.fullmatch(r"[a-f0-9]{40}", revision), "Expected full source revision")
    check(not output.exists() and not output.is_symlink(), "Choose a new output directory")
    pins = sums(verified(base / "SHA256SUMS", SUMS))
    check(pins[SOURCE] == SOURCE_HASH, "Wrong upstream sources")
    prior = json.loads(verified(base / "BUILD-INFO.json", pins["BUILD-INFO.json"]))
    check(prior["version"] == "0.91b" and prior["component_abi"] == ABI
          and prior["redirect_abi"] == REDIRECT_ABI and prior["min_image_version"] == "0.9b"
          and prior["arm64_page_kib"] == 4 and prior["component_updates"] is True,
          "Unexpected upgrade policy")
    upx = upx.resolve(strict=True)
    check(subprocess.check_output([upx, "--version"], text=True).splitlines()[0] == "upx 5.3.1",
          "Expected UPX 5.3.1")
    core, sources = core_assets(base, pins, inputs)
    doc = dict(prior, version=release, created=CREATED, source_commit=revision,
               base_version=prior["version"], upgrade_from="0.9b",
               tested_upgrade_from=["0.9b", "0.91b"] + (["0.92b"] if release == "0.93b" else []), mihomo_source_sha256=sha(sources),
               rust_release_opt_level="z", images={})
    if release not in CONTRACT["historical"]:
        doc["update"] = CONTRACT["template"].copy()
        doc["tested_upgrade_from"] = []
    output.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        kit = Path(tmp) / release
        kit.mkdir()
        (kit / CORE_INFO).write_bytes(encode(core))
        (kit / SOURCE).write_bytes(sources)
        for license_name in ("LICENSE.mihomo", "LICENSE.zstd"):
            (kit / license_name).write_bytes(verified(base / license_name, pins[license_name]))
        for cpu in PLATFORMS:
            files = programs(inputs, cpu, core, upx, panel_version=release)
            check(b"UVPNC-RAM-1" in files["panel"], "RAM update ABI missing")
            for name, (arch, _) in IMAGES.items():
                if arch != cpu:
                    continue
                old = prior["images"][name]
                check(old["sha256"] == pins[name], "Image hash mismatch")
                doc["images"][name] = image(base / name, old, kit / name, files,
                                            revision, release=release, layered=release not in CONTRACT["historical"])
                check_image(release, name.removeprefix("universal-vpn-core-").removesuffix(".tar"), doc["images"][name])
        (kit / "BUILD-INFO.json").write_bytes(encode(doc))
        (kit / "SHA256SUMS").write_bytes("".join(
            f"{sha(regular(p))}  {p.name}\n" for p in sorted(kit.iterdir())).encode())
        # Re-read the on-disk bytes as an updater would. No scripts have
        # been written yet, but the installer must be renderable already.
        verify_kit(kit, release, installers=False)
        kit.rename(output)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("base", "inputs", "output", "upx"):
        cli.add_argument("--" + key, type=Path, required=True)
    cli.add_argument("--revision", required=True)
    cli.add_argument("--release", default=VERSION)
    try:
        build(**vars(cli.parse_args()))
    except ContractError as error:
        cli.exit(1, f"{error}\n")
