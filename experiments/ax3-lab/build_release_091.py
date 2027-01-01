#!/usr/bin/env python3
"""Build a unified 0.91b catalog and eight RouterOS OCI images from verified 0.9b layers.

The inputs directory contains trusted plain and UPX pairs, checked by decompression.
No code from an image is run. For rebuilds --pc accepts the PC images from the
published 0.91b kit, checked against the SHA256SUMS in the tagged source tree.
Use --finalize after adding the RouterOS scripts and release notes.
"""
import argparse
import io
import json
from pathlib import Path
import re
import subprocess
import tarfile
import tempfile
import zipfile

from build_pc_09 import binary as pc_binary
from build_release_076 import CREATED, FLAGS
from build_release_077 import NOTICES
from build_release_08 import regular, sums
from build_veth_preview import PANEL, STAMP, check, layer, package, sha, unpack, verified
from stage_update import check_binary

VERSION = "0.91b"
BASE_VERSION = "0.9b"
RELEASE_SUMS = Path(__file__).resolve().parents[2] / "version" / VERSION / "universal-vpn" / "SHA256SUMS"
MIHOMO = "v1.19.36"
SOURCE = "mihomo-1.19.36-uvpnc-source.zip"
CORE_INFO = "MIHOMO-BUILD-INFO.json"
SOURCE_HASH = "e9d7653723eb929979632b6ed9464d6906db96fefe6996d6de7eed717b7e6891"
CORE_INFO_HASH = "4556ed282ab9ce64c914e055f17bb81d3710d2658368fb1ee81fd7eecbd8def3"
ARM_SUMS = "8a19a9a98df9e8758314b1d021cba3776528ea662003c4566353b1f5c3c2a628"
PC_SUMS = "21066d7aa3a7b2ad1a985e1c219d2b9e6f20d9eb5570f9269050390868fbe8d3"
# 0.9b reads component_abi for its catalog and probes native-redirect-abi
# separately in the supervisor. Keep both contracts explicit.
ABI = "UVPNC-AX3-SUPERVISOR-1"
REDIRECT_ABI = ABI + "+REDIRECT-1"
PLATFORMS = {"armv7": "linux/arm/v7", "arm64": "linux/arm64",
             "386": "linux/386", "amd64": "linux/amd64"}
IMAGES = {f"universal-vpn-core-{arch}{suffix}.tar": (arch, suffix)
          for arch in PLATFORMS for suffix in ("", "-upx")}


def baseline(folder, expected):
    data = regular(folder / "SHA256SUMS")
    # PC 0.9b existed only in the lab. For a public rebuild the same Alpine
    # rootfs and entrypoint are available in the tagged 0.91b release.
    published = expected == PC_SUMS and sha(data) != expected
    if published:
        check(regular(RELEASE_SUMS).replace(b"\r\n", b"\n") == data, "Unrecognized PC base")
    else:
        check(sha(data) == expected, "Base checksum list changed")
    known = sums(data)
    doc = json.loads(verified(folder / "BUILD-INFO.json", known["BUILD-INFO.json"]))
    if published:
        check(doc["version"] == VERSION and doc["redirect_abi"] == REDIRECT_ABI
              and doc["mihomo"] == MIHOMO, "Expected the published 0.91b PC kit")
    else:
        check(doc["version"] == BASE_VERSION and doc["component_abi"] == REDIRECT_ABI
              and doc["mihomo"] == "v1.19.35", "Expected a stock REDIRECT base")
    return doc, known


def source_files(folder):
    meta = folder / CORE_INFO
    data = verified(meta if meta.exists() else folder / "BUILD-INFO.json", CORE_INFO_HASH)
    info = json.loads(data)
    source = verified(folder / SOURCE, SOURCE_HASH)
    with zipfile.ZipFile(io.BytesIO(source)) as z:
        check(z.testzip() is None, "Damaged Mihomo archive")
        pins = sums(z.read("EXPECTED-SHA256SUMS"))
        check(info["version"] == MIHOMO and info["tags"] == "with_gvisor,no_naive"
              and json.loads(z.read("BUILD-INFO.json"))["commit"] == info["commit"],
              "Wrong Mihomo version or source")
        for arch, suffix in IMAGES.values():
            key = "mihomo-" + arch + (".upx" if suffix else "")
            check(pins[key] == info["variants"][arch + suffix]["sha256"], "Source mismatch: " + key)
        licenses = {"LICENSE.mihomo": z.read("LICENSE")}
    return info, {SOURCE: source, CORE_INFO: data, **licenses}


def programs(folder, arch, core, upx, *, panel_version=VERSION):
    files = {}
    for kind, prefix in (("panel", "uvpnc-lab"), ("core", "mihomo")):
        path = folder / f"{prefix}-{arch}"
        plain = regular(path)
        packed = regular(path.with_suffix(".upx"))
        if arch.startswith("arm"):
            check_binary("panel" if kind == "panel" else "mihomo", plain, arch)
        else:
            pc_binary(plain, arch)
        check(b"UPX!" not in plain[:4096] and b"UPX!" in packed[:4096]
              and packed[:7] == plain[:7] and packed[18:20] == plain[18:20],
              "Wrong UPX target: " + path.name)
        if kind == "core":
            for suffix, payload in (("", plain), ("-upx", packed)):
                ref = core["variants"][arch + suffix]
                check(sha(payload) == ref["sha256"] and len(payload) == ref["bytes"],
                      "Wrong Mihomo executable: " + arch + suffix)
        else:
            check(all(mark in plain for mark in (panel_version.encode(), REDIRECT_ABI.encode(),
                      b"uvpnc-archive", b"published_vpn_endpoints")), "Wrong panel version or ABI: " + arch)
        with tempfile.TemporaryDirectory() as work:
            tmp = Path(work)
            (tmp / "packed").write_bytes(packed)
            subprocess.run([upx, "-q", "-d", "-o", "restored", "packed"],
                           cwd=tmp, stdout=subprocess.DEVNULL, check=True)
            check((tmp / "restored").read_bytes() == plain, "Wrong UPX contents: " + path.name)
        files[kind], files["packed_" + kind] = plain, packed
    return files


def notices(old, arch):
    if old.startswith(b"Universal VPN Core 0.91b\n"):
        return old
    head = old.split(b"See bundled 0.83b source.", 1)[0].rstrip()
    head = head.replace(b"Universal VPN Core 0.9b", b"Universal VPN Core 0.91b")
    head = head.replace(b"v1.19.35", MIHOMO.encode()).replace(b"/tag/v0.83b", b"/tag/v0.91b")
    if arch != "arm64":
        head = b"\n".join(line for line in head.splitlines() if not line.startswith(b"The ARM64 iptables"))
    return head.rstrip() + b"\n\nMihomo source and UvpnC patches: " + SOURCE.encode() + b"\n"


def image(src, old, target, files, revision, *, release=VERSION, layered=False, base_updates=None):
    arch, suffix = IMAGES[src.name]
    check(old["version"] in (BASE_VERSION + suffix, VERSION + suffix) and old["platform"] == PLATFORMS[arch],
          "Wrong image version or platform")
    layout, index, manifest, config, raw = unpack(verified(src, old["sha256"]), old)
    with tarfile.open(fileobj=io.BytesIO(raw)) as archive:
        previous = archive.extractfile(NOTICES).read()
        check(archive.getmember("usr/local/bin/mihomo").linkname == "/mihomo", "Core alias")
    version = release + suffix
    prefix = "packed_" if suffix else ""
    updates = {
        PANEL: (old[prefix + "panel_sha256"], files[prefix + "panel"]),
        "mihomo": (old[prefix + "core_sha256"], files[prefix + "core"]),
        STAMP: (sha((old["version"] + "\n").encode()), (version + "\n").encode()),
        NOTICES: (sha(previous), notices(previous, arch).replace(VERSION.encode(), release.encode())),
    }
    if base_updates:
        check(not updates.keys() & base_updates.keys(), "Alpine updates overlap application files")
        updates.update(base_updates)
    payload, fingerprint, sizes = layer(raw, updates)
    del raw
    cfg = config["config"]
    mode = old["tcp_ingress"]
    gc = 50 if arch == "armv7" else 100
    check("UVPNC_TCP_INGRESS=" + mode in cfg["Env"] and f"GOGC={gc}" in cfg["Env"],
          "Unexpected runtime configuration")
    cfg["Labels"].update({"org.opencontainers.image.revision": revision,
                          "org.opencontainers.image.version": version})
    config["created"] = CREATED
    for history in config["history"]:
        history.update(created=CREATED, created_by=history["created_by"].replace(old["version"], version))
    parts = [] if layered else None
    ident = package(target, layout, index, manifest, config, payload, layer_info=parts)
    data = target.read_bytes()
    check(len(data) <= 32 * 1024**2, "RAM disk capacity exceeded: " + target.name)
    row = dict(version=version, platform=old["platform"], image_id=ident, source_image_id=old["image_id"],
               base_sha256=old["sha256"], layer_sha256=manifest["layers"][0]["digest"][7:],
               panel_sha256=sha(files["panel"]), core_sha256=sha(files["core"]), tcp_ingress=mode,
               gogc=gc, sha256=sha(data), bytes=len(data), sizes=sizes, rootfs_bytes=len(payload))
    if layered:
        del row["layer_sha256"]
        row["layers"] = parts
        check(sum(part["blocks_4k"] for part in parts) == sizes["blocks_4k"], "Layer allocation mismatch")
    if arch == "armv7":
        row["legacy_sha256"] = old["legacy_sha256"]
    if suffix:
        row.update(packed_panel_sha256=sha(files["packed_panel"]), packed_core_sha256=sha(files["packed_core"]),
                   upx="upx 5.3.1", upx_flags=FLAGS)
    *actual, body = unpack(data, row)
    check(actual == [layout, index, manifest, config] and (layered or body == payload), "OCI verification failed")
    if layered:
        for metadata, _ in fingerprint.values():
            metadata.update(mtime=0, uname="", gname="")
    check(layer(body, updates, fingerprint)[2] == sizes, "Rootfs sizes changed")
    print(target.name, len(data), ident, flush=True)
    return row


def finalize(output):
    """Refresh sums after adding public scripts and documentation. Do not silently re-pin changed images."""
    info = regular(output / "BUILD-INFO.json")
    doc = json.loads(info)
    check(doc["version"] == VERSION and set(doc["images"]) == set(IMAGES)
          and doc["component_abi"] == ABI and doc["component_updates"] is True
          and doc["redirect_abi"] == REDIRECT_ABI and doc["min_image_version"] == BASE_VERSION
          and doc["mihomo"] == MIHOMO and doc["arm64_page_kib"] == 4 and len(info) <= 128 * 1024,
          "Unexpected component catalog")
    hashes = {p.name: sha(regular(p)) for p in sorted(output.iterdir()) if p.name != "SHA256SUMS"}
    check(hashes.get(SOURCE) == SOURCE_HASH and hashes.get(CORE_INFO) == CORE_INFO_HASH
          and {"LICENSE.mihomo", "LICENSE.zstd"} <= hashes.keys(), "Missing or changed sources or licenses")
    for name, (arch, suffix) in IMAGES.items():
        row = doc["images"][name]
        check(hashes.get(name) == row["sha256"] and (output / name).stat().st_size == row["bytes"]
              and row["platform"] == PLATFORMS[arch] and row["version"] == VERSION + suffix,
              "Image or manifest changed: " + name)
    path = output / "SHA256SUMS"
    check(not path.is_symlink(), "Invalid output path")
    if path.exists():
        pinned = sums(regular(path))
        for name in ("BUILD-INFO.json", "LICENSE.mihomo", "LICENSE.zstd"):
            check(pinned[name] == hashes[name], "Release metadata changed: " + name)
    path.write_bytes("".join(f"{digest}  {name}\n" for name, digest in hashes.items()).encode())


def build(base, pc, inputs, mihomo, output, revision, upx):
    check(re.fullmatch(r"[a-f0-9]{40}", revision), "Expected full commit ID")
    check(not output.exists(), "Use a new output directory")
    upx = upx.resolve(strict=True)
    check(subprocess.check_output([upx, "--version"], text=True).splitlines()[0] == "upx 5.3.1",
          "Expected UPX 5.3.1")
    arm, arm_sums = baseline(base, ARM_SUMS)
    x86, pc_sums = baseline(pc, PC_SUMS)
    core, assets = source_files(mihomo)
    check(sha(assets["LICENSE.mihomo"]) == arm_sums["LICENSE.mihomo"], "Mihomo license changed")
    assets["LICENSE.zstd"] = verified(base / "LICENSE.zstd", arm_sums["LICENSE.zstd"])
    doc = dict(version=VERSION, source_commit=revision, created=CREATED, base_version=BASE_VERSION,
               min_image_version=BASE_VERSION, upgrade_from=BASE_VERSION, clean_install_required=False,
               component_updates=True, component_abi=ABI, redirect_abi=REDIRECT_ABI,
               arm64_page_kib=arm["arm64_page_kib"], alpine=arm["alpine"], rust=arm["rust"],
               additional_clients=[], go=core["go"].removeprefix("go"), mihomo=MIHOMO,
               mihomo_revision=core["commit"], mihomo_source=SOURCE, mihomo_source_sha256=SOURCE_HASH,
               mihomo_tags=core["tags"], redirect_idle_seconds=30,
               core_patches=["patches/" + p["name"] for p in core["common_patches"]],
               extra_patches={arch: ["patches/" + p["name"] for p in core["extra_except_armv7"]]
                              for arch in PLATFORMS if arch != "armv7"}, images={})
    output.mkdir(parents=True)
    for name, payload in assets.items():
        (output / name).write_bytes(payload)
    for arch in PLATFORMS:
        folder, info, known = (base, arm, arm_sums) if arch.startswith("arm") else (pc, x86, pc_sums)
        files = programs(inputs, arch, core, upx)
        for name, (machine, _) in IMAGES.items():
            if machine == arch:
                old = info["images"][name]
                check(known[name] == old["sha256"], "Base image SHA mismatch")
                doc["images"][name] = image(folder / name, old, output / name, files, revision)
    (output / "BUILD-INFO.json").write_bytes((json.dumps(doc, indent=2) + "\n").encode())
    finalize(output)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--output", type=Path, required=True)
    cli.add_argument("--finalize", action="store_true", help="Refresh SHA256SUMS only")
    for key in ("base", "pc", "inputs", "mihomo", "upx"):
        cli.add_argument("--" + key, type=Path)
    cli.add_argument("--revision")
    args = cli.parse_args()
    if args.finalize:
        finalize(args.output)
    else:
        if not all((args.base, args.pc, args.inputs, args.mihomo, args.revision, args.upx)):
            cli.error("A new build requires --base --pc --inputs --mihomo --revision --upx")
        build(args.base, args.pc, args.inputs, args.mihomo, args.output, args.revision, args.upx)
