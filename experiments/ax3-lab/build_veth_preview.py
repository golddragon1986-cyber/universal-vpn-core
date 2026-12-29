#!/usr/bin/env python3
"""Build a local VETH preview from verified 0.76b OCI archives and a trusted panels.json.

The producer of panels.json must check that UPX --best --lzma round-trips the
two binaries before recording their digests. This tool runs no image programs.
Only the panel, image version file and OCI version/revision labels change.
"""
import argparse
import copy
from datetime import datetime, timezone
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import re
import struct
import tarfile
import tempfile
import time
import oci_layers

VERSION = "0.76b-veth1"
RELEASE_SUMS = "eda9c08759eb933630adc99826cf80d4941ea8796d7a645d60791cb240b4d374"
PANEL = "usr/local/bin/uvpnc-lab"
STAMP = "usr/local/lib/mihomo-panel/VERSION"
ASSETS = ("LICENSE.mihomo", "LICENSE.zstd", "mihomo-v1.19.35-uvpnc-source.tar.gz")
PLATFORMS = {"armv7": "linux/arm/v7", "arm64": "linux/arm64"}
IMAGES = {f"universal-vpn-core-{a}{s}.tar": (a, s) for a in PLATFORMS for s in ("", "-upx")}


def check(condition, message):
    if not condition:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def verified(path, digest):
    check(not path.is_symlink() and path.is_file(), f"Not a regular file: {path}")
    data = path.read_bytes()
    check(sha(data) == digest, f"SHA-256 mismatch: {path}")
    return data


def encode(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":")).encode()


def panel_inputs(folder):
    pins = json.loads((folder / "panels.json").read_text(encoding="utf-8-sig"))
    check(pins.keys() == PLATFORMS.keys(), "Expected both ARM targets")
    panels = {}
    for arch, hashes in pins.items():
        check(set(hashes) == {"panel_sha256", "packed_panel_sha256"}, "Unexpected panels.json fields")
        for suffix, key in (("", "panel_sha256"), (".upx", "packed_panel_sha256")):
            path = folder / ("uvpnc-lab-" + arch + suffix)
            data = verified(path, hashes[key])
            bits, machine = (1, 40) if arch == "armv7" else (2, 183)
            check(data[:7] == b"\x7fELF" + bytes([bits, 1, 1]) and len(data) >= 4096
                  and struct.unpack_from("<H", data, 18)[0] == machine, f"Incorrect ELF target: {path}")
            check((b"UPX!" in data[:4096]) == bool(suffix), f"Incorrect UPX state: {path}")
            if not suffix:
                check(b"UVPNC-AX3-SUPERVISOR-1" in data and b"0.76b" in data, f"Wrong panel ABI: {path}")
            panels[arch, bool(suffix)] = data
    return panels


def unpack(data, item):
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:") as outer:
        names = {"oci-layout", "index.json"}

        def blob(desc):
            name = "blobs/" + desc["digest"].replace(":", "/")
            names.add(name)
            content = outer.extractfile(name).read()
            check(len(content) == desc["size"] and "sha256:" + sha(content) == desc["digest"],
                  f"Invalid OCI descriptor: {name}")
            return content

        layout = outer.extractfile("oci-layout").read()
        check(json.loads(layout)["imageLayoutVersion"] == "1.0.0", "Unexpected OCI layout")
        index = json.load(outer.extractfile("index.json"))
        ref, = index["manifests"]
        manifest = json.loads(blob(ref))
        config = json.loads(blob(manifest["config"]))
        check(manifest["config"]["digest"] == "sha256:" + item["image_id"], "Wrong image ID")
        check(index["schemaVersion"] == manifest["schemaVersion"] == 2, "Wrong OCI schema")
        platform = {key: config[key] for key in ("os", "architecture", "variant") if key in config}
        check(platform == ref["platform"] and "/".join(platform.values()) == item["platform"], "Wrong platform")
        check(config["config"]["Labels"]["org.opencontainers.image.version"] == item["version"], "Wrong version")
        raw = oci_layers.flat_view(manifest, config, item, blob)
        check(len(outer.getmembers()) == len(names) == 4 + len(manifest["layers"]) and set(outer.getnames()) == names
              and all(m.isfile() for m in outer), "Duplicate or unexpected OCI entries")
    return layout, index, manifest, config, raw


def layer(raw, updates, expected=None):
    """Fingerprint every entry, including link targets, modes and ownership."""
    entries = {}
    sizes = dict(files=0, blocks_4k=0, xtables=0)
    out = io.BytesIO()
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as base:
        target = tarfile.open(fileobj=out, mode="w", format=tarfile.GNU_FORMAT) if expected is None else None
        try:
            for m in base:
                path = m.name
                check(path and path not in entries and not path.startswith("/") and ".." not in path.split("/")
                      and (m.isfile() or m.issym() or m.isdir()), f"Unexpected rootfs entry: {path}")
                if path in updates:
                    check(m.isfile() and (path != PANEL or m.mode & 0o111), f"Invalid file: {path}")
                body = base.extractfile(m).read() if m.isfile() else None
                if target and path in updates:
                    old_hash, body_new = updates[path]
                    check(sha(body) == old_hash, f"Unexpected base content: {path}")
                    m = copy.copy(m)
                    m.size, body = len(body_new), body_new
                if path in updates:
                    check(body == updates[path][1], f"Replacement mismatch: {path}")
                if m.isfile():
                    sizes["files"] += m.size
                    sizes["blocks_4k"] += (m.size + 4095) // 4096 * 4096
                    if path.startswith("usr/lib/xtables/"):
                        sizes["xtables"] += m.size
                    if path in ("mihomo", PANEL):
                        sizes["core" if path == "mihomo" else "panel"] = m.size
                metadata = m.get_info()
                # The header checksum is regenerated by tarfile when size changes.
                metadata.pop("chksum", None)
                entries[path] = (metadata, sha(body) if body is not None else None)
                if target:
                    target.addfile(m, io.BytesIO(body) if body is not None else None)
        finally:
            if target:
                target.close()
    check(set(updates) <= entries.keys(), "Missing replacement targets")
    if expected is not None:
        check(entries == expected, "Unexpected change to rootfs metadata or content")
    return out.getvalue(), entries, sizes


def package(path, layout, index, manifest, config, raw, *, layer_info=None):
    blobs = {}

    def update(desc, body):
        digest = sha(body)
        desc.update(digest="sha256:" + digest, size=len(body))
        blobs["blobs/sha256/" + digest] = body

    if layer_info is None:
        config["rootfs"]["diff_ids"] = ["sha256:" + sha(raw)]
        update(manifest["config"], encode(config))
        update(manifest["layers"][0], gzip.compress(raw, compresslevel=9, mtime=0))
    else:
        manifest["layers"] = []
        config["rootfs"]["diff_ids"] = []
        config["history"] = []
        for packed, details in oci_layers.split(raw):
            desc = {"mediaType": oci_layers.MEDIA}
            update(desc, packed)
            manifest["layers"].append(desc)
            config["rootfs"]["diff_ids"].append("sha256:" + details["diff_id"])
            config["history"].append(dict(created=config["created"], created_by="UvpnC " + details["name"]))
            layer_info.append(details)
        update(manifest["config"], encode(config))
    update(index["manifests"][0], encode(manifest))
    with tarfile.open(path, mode="x", format=tarfile.GNU_FORMAT) as outer:
        payload = {"oci-layout": layout, "index.json": encode(index), **dict(reversed(blobs.items()))}
        if layer_info is not None:
            order = [index["manifests"][0], manifest["config"], *manifest["layers"]]
            payload = {"oci-layout": layout, "index.json": encode(index)}
            for desc in order:
                key = "blobs/sha256/" + desc["digest"][7:]
                payload[key] = blobs[key]
        for name, body in payload.items():
            entry = tarfile.TarInfo(name)
            entry.size = len(body)
            outer.addfile(entry, io.BytesIO(body))
    return manifest["config"]["digest"].split(":")[1]


def image(source, destination, old, panels, arch, suffix, revision):
    check(old["platform"] == PLATFORMS[arch] and old["version"] == "0.76b" + suffix, source.name)
    layout, index, manifest, config, raw = unpack(verified(source, old["sha256"]), old)
    prefix = "packed_" if suffix else ""
    tag = VERSION + suffix
    updates = {PANEL: (old[prefix + "panel_sha256"], panels[arch, bool(suffix)]),
               STAMP: (sha((old["version"] + "\n").encode()), (tag + "\n").encode())}
    new_raw, fingerprints, sizes = layer(raw, updates)
    del raw
    check(fingerprints["mihomo"][1] == old[prefix + "core_sha256"], "Mihomo checksum mismatch")
    config["config"]["Labels"].update({"org.opencontainers.image.version": tag,
                                       "org.opencontainers.image.revision": revision})
    image_id = package(destination, layout, index, manifest, config, new_raw)
    del new_raw
    result = dict(old, version=tag, image_id=image_id, panel_sha256=sha(panels[arch, False]), sizes=sizes)
    if suffix:
        result["packed_panel_sha256"] = sha(panels[arch, True])
    data = destination.read_bytes()
    *actual, output_raw = unpack(data, result)
    check(actual == [layout, index, manifest, config], "Changed OCI configuration")
    _, _, measured = layer(output_raw, updates, fingerprints)
    check(sizes == measured, "Changed image sizes")
    result.update(bytes=len(data), sha256=sha(data))
    print(source.name, image_id, flush=True)
    return result


def build(base, panels, output, revision):
    check(not output.exists() and not output.is_symlink(), f"Output already exists: {output}")
    check(re.fullmatch(r"[0-9a-f]{40}", revision), "Expected a full 40-digit source revision")
    sums = verified(base / "SHA256SUMS", RELEASE_SUMS)
    known = {line[66:]: line[:64] for line in sums.decode().splitlines()}
    info = json.loads(verified(base / "BUILD-INFO.json", known["BUILD-INFO.json"]))
    check(info["version"] == "0.76b" and info["images"].keys() == IMAGES.keys(), "Unexpected release")
    for name, item in info["images"].items():
        check(known[name] == item["sha256"], "Inconsistent base manifest")
    binaries = panel_inputs(panels)
    created = datetime.fromtimestamp(int(os.environ.get("SOURCE_DATE_EPOCH", time.time())), timezone.utc)
    info.update(version=VERSION, source_commit=revision, created=created.strftime("%Y-%m-%dT%H:%M:%SZ"))
    output.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        folder = Path(tmp) / VERSION
        folder.mkdir()
        for name in ASSETS:
            (folder / name).write_bytes(verified(base / name, known[name]))
        for name, (arch, suffix) in IMAGES.items():
            info["images"][name] = image(base / name, folder / name, info["images"][name],
                                         binaries, arch, suffix, revision)
        (folder / "BUILD-INFO.json").write_bytes((json.dumps(info, indent=2) + "\n").encode())
        check({p.name for p in folder.iterdir()} == {*IMAGES, *ASSETS, "BUILD-INFO.json"}, "Unexpected files")
        check(not output.exists(), f"Output already exists: {output}")
        folder.rename(output)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for name in ("base", "panels", "output"):
        cli.add_argument("--" + name, type=Path, required=True)
    cli.add_argument("--revision", required=True)
    build(**vars(cli.parse_args()))
