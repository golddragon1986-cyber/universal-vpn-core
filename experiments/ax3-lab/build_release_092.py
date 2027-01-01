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
from build_veth_preview import package, unpack
from build_release_091 import (
    ABI, CORE_INFO, CREATED, FLAGS, IMAGES, MIHOMO, PLATFORMS, REDIRECT_ABI,
    SOURCE, SOURCE_HASH, check, image, programs, regular, sha, sums, verified,
)

VERSION = "0.92b"
CORE_PREDECESSOR = {"0.95b": "0.95rc", "0.96b": "0.95b", "0.97b": "0.96b",
                    "0.971b": "0.97b", "0.98b": "0.971b"}


def encode(value):
    return (json.dumps(value, indent=2, ensure_ascii=False) + "\n").encode()


def core_assets(base, pins, inputs, core_source=None, release=VERSION):
    if release in CORE_PREDECESSOR:
        # Pin the complete source archive and metadata to the preceding build.
        prior = CORE_PREDECESSOR[release]
        check(core_source is not None, f"Use --core-source with the published {prior} Mihomo source ZIP")
        kit = Path(__file__).resolve().parents[2] / "version" / prior / "universal-vpn"
        refs = sums(regular(kit / "SHA256SUMS"))
        sources = verified(core_source, refs[SOURCE])
        info = verified(kit / CORE_INFO, refs[CORE_INFO])
        with zipfile.ZipFile(io.BytesIO(sources)) as z:
            check(z.read("BUILD-INFO.json") == info and
                  z.read("LICENSE") == verified(base / "LICENSE.mihomo", pins["LICENSE.mihomo"]),
                  "Mihomo source metadata mismatch")
        return json.loads(info), sources
    if core_source is not None:
        # Do not silently attach pre-Fix-1 sources to the rule-ID binaries.
        assets=Path(__file__).resolve().parents[2]/"version/0.93b/fix1/uvpnc-0.93b-fix1-SHA256SUMS"
        ref=sums(regular(assets))["uvpnc-0.93b-fix1-source.zip"]
        body=verified(core_source,ref)
        with zipfile.ZipFile(io.BytesIO(body)) as z:
            meta=json.loads(z.read("BUILD-INFO.json"))
            check(z.testzip() is None and meta["version"]==MIHOMO and meta["upx_flags"]==FLAGS
                  and meta.get("fix1_after_original_patches") and z.read("LICENSE")==verified(base/"LICENSE.mihomo",pins["LICENSE.mihomo"]),
                  "Invalid Fix 1 source package")
            return meta,body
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


def compat_sources(original, meta, inputs):
    """Ship the actual updated sources for every 0.95rc Mihomo binary."""
    from build_compat_093 import PATCH
    patch = regular(PATCH)
    item = {"name": PATCH.name, "sha256": sha(patch), "bytes": len(patch)}
    meta.update(tags="with_gvisor", compatibility_after_fix1=[item], variants={})
    meta["ldflags"] = meta["ldflags"].replace("+uvpnc-rule-ids-v1", "+uvpnc-rule-ids-v1+uvpnc-compat-v1")
    expected = []
    for arch in PLATFORMS:
        for ext, suffix in (("", ""), (".upx", "-upx")):
            name = "mihomo-" + arch + ext
            body = regular(inputs / name)
            if not ext:
                check(b"uvpnc-rule-ids-v1+uvpnc-compat-v1" in body, "Missing compatibility patch")
            meta["variants"][arch + suffix] = {"sha256": sha(body), "bytes": len(body)}
            expected.append(f"{sha(body)}  {name}\n")
    with zipfile.ZipFile(io.BytesIO(original)) as z:
        contents = {name:z.read(name) for name in z.namelist() if not name.endswith("/")}
    for tree in ("base", "meter2"):
        with tempfile.TemporaryDirectory() as work:
            for name, body in contents.items():
                if name.startswith(tree + "/"):
                    p = Path(work) / name.split("/",1)[1]
                    p.parent.mkdir(parents=True,exist_ok=True)
                    p.write_bytes(body)
            subprocess.run(["git","-c","core.autocrlf=false","apply","--no-index",str(PATCH)],cwd=work,check=True)
            for p in Path(work).rglob("*"):
                if p.is_file():
                    contents[tree+"/"+p.relative_to(work).as_posix()] = p.read_bytes()
    contents["patches/"+PATCH.name] = patch
    contents["BUILD-INFO.json"] = encode(meta)
    contents["EXPECTED-SHA256SUMS"] = "".join(sorted(expected)).encode()
    contents["rebuild.sh"] = contents["rebuild.sh"].replace(
        b"with_gvisor,no_naive",b"with_gvisor").replace(b"+uvpnc-rule-ids-v1",b"+uvpnc-rule-ids-v1+uvpnc-compat-v1")
    contents["README.md"] = ("# UvpnC 0.95rc · Mihomo v1.19.36\n\n"
        "The base and meter2 trees include all patches through 0.93b Fix 1 and mihomo-093-compat.patch. "
        "Run sh rebuild.sh using Go 1.27.5 and UPX 5.3.1. Use base for ARMv7 and meter2 for the other targets. "
        "To start from upstream, apply the common and platform patches, the Fix 1 patches and finally compatibility_after_fix1 in BUILD-INFO.json.\n\n"
        "Оба дерева уже включают исправления Fix 1 и патч совместимости 0.95rc. "
        "Сборка всех восьми вариантов и проверка контрольных сумм выполняются командой sh rebuild.sh.\n").encode()
    contents["SHA256SUMS"] = "".join(f"{sha(content)}  {name}\n"
        for name,content in sorted(contents.items()) if name!="SHA256SUMS").encode()
    buf=io.BytesIO()
    with zipfile.ZipFile(buf,"w") as z:
        for name,body in sorted(contents.items()):
            info=zipfile.ZipInfo(name,(1980,1,1,0,0,0))
            info.create_system=3
            info.external_attr=(0o100755 if name.endswith(".sh") else 0o100644)<<16
            z.writestr(info,body,compress_type=zipfile.ZIP_DEFLATED,compresslevel=9)
    return meta,buf.getvalue()


def compatibility_tar(kit, name, multi):
    """The old component updater needs this exact name and one gzip member."""
    data = (kit / "registry" / name).read_bytes()
    check(sha(data) == multi["sha256"], "Unexpected registry TAR")
    layout, index, manifest, config, raw = unpack(data, multi)
    manifest["layers"] = manifest["layers"][:1]
    config["history"] = [dict(created=config["created"], created_by="UvpnC compatibility image")]
    target = kit / name
    ident = package(target, layout, index, manifest, config, raw)
    registry = {k:multi[k] for k in ("bytes","sha256","image_id","layers")}
    row = {k:v for k,v in multi.items() if k not in registry}
    row.update(image_id=ident, layer_sha256=manifest["layers"][0]["digest"][7:],
               bytes=target.stat().st_size, sha256=sha(target.read_bytes()), registry=registry,
               rootfs_bytes=len(raw))
    check(ident!=multi["image_id"] and unpack(target.read_bytes(),row)[-1]==raw, "Compatibility image mismatch")
    return row


def build(base, inputs, output, revision, upx, release=VERSION, core_source=None):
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
    core, sources = core_assets(base, pins, inputs, core_source, release)
    if release == "0.95rc":
        check(core_source is not None, "Use --core-source with the published Fix 1 source archive")
        core, sources = compat_sources(sources, core, inputs)
    doc = dict(prior, version=release, created=CREATED, source_commit=revision,
               base_version=prior["version"], upgrade_from="0.9b",
               tested_upgrade_from=["0.9b", "0.91b"] + (["0.92b"] if release == "0.93b" else []), mihomo_source_sha256=sha(sources),
               rust_release_opt_level="z", images={})
    if release == "0.95rc" or release in CORE_PREDECESSOR:
        doc["mihomo_tags"] = core["tags"]
        doc["extra_patches"] = {
            arch: doc["extra_patches"].get(arch, []) +
                  ["patches/"+p["name"] for p in core["fix1_after_original_patches"][arch]] +
                  ["patches/"+p["name"] for p in core["compatibility_after_fix1"]]
            for arch in PLATFORMS}
    if release not in CONTRACT["historical"]:
        doc["update"] = CONTRACT["template"].copy()
        doc["tested_upgrade_from"] = []
    bases = {}
    if release == "0.98b":
        from alpine_098 import load_bases
        bases, doc["alpine_packages"] = load_bases(inputs)
    output.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        kit = Path(tmp) / release
        kit.mkdir()
        layered = release not in CONTRACT["historical"]
        # The bridge must still be readable by the one-layer 0.93b updater.
        dual = layered and release != "0.95rc"
        registry = kit / "registry" if dual else kit
        if dual:
            registry.mkdir()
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
                row = image(base / name, old, registry / name, files,
                            revision, release=release, layered=layered, base_updates=bases.get(cpu))
                doc["images"][name] = compatibility_tar(kit,name,row) if dual else row
                check_image(release, name.removeprefix("universal-vpn-core-").removesuffix(".tar"), doc["images"][name])
        (kit / "BUILD-INFO.json").write_bytes(encode(doc))
        if dual:
            (registry / "SHA256SUMS").write_bytes("".join(
                f"{doc['images'][k]['registry']['sha256']}  {k}\n" for k in sorted(doc["images"])).encode())
        (kit / "SHA256SUMS").write_bytes("".join(
            f"{sha(regular(p))}  {p.name}\n" for p in sorted(kit.iterdir()) if p.is_file()).encode())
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
    cli.add_argument("--core-source", type=Path, help="Mihomo source ZIP from the pinned predecessor (0.971b for 0.98b), or the 0.93b Fix 1 ZIP for 0.94b and 0.95rc")
    try:
        build(**vars(cli.parse_args()))
    except ContractError as error:
        cli.exit(1, f"{error}\n")
