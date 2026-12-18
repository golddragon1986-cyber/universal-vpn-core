#!/usr/bin/env python3
"""Package an offline, uncompressed ARM64 lab image. Does not publish or install."""
import argparse
import json
from datetime import datetime, timezone
from pathlib import Path
import re
from build_veth_preview import PANEL, STAMP, check, layer, package, sha, unpack, verified

NAME = "universal-vpn-core-arm64.tar"
VERSION = "0.77b-personal1"
PINS = "53e17d96b479f3e46c60fc3e2e15656f2cb9bafc544baf1abcda215de6f86b69"


def build(base, panel, core, revision, output):
    check(re.fullmatch(r"[a-f0-9]{40}", revision), "Expected full git revision")
    pins = {l[66:]:l[:64] for l in verified(base/"SHA256SUMS", PINS).decode().splitlines()}
    source = json.loads(verified(base/"BUILD-INFO.json", pins["BUILD-INFO.json"]))
    row = source["images"][NAME]
    check(row["version"] == "0.77b" and row["sha256"] == pins[NAME], "Unexpected source release")
    layout, index, manifest, config, raw = unpack(verified(base/NAME, pins[NAME]), row)
    binary, engine = panel.read_bytes(), core.read_bytes()
    for data in (binary, engine):
        check(data[:7] == b"\x7fELF\x02\x01\x01" and data[18:20] == b"\xb7\0"
              and b"UPX!" not in data[:4096] and b"uvpnc-client-dns" in data, "Wrong ARM64 build")
    check(VERSION.encode() in binary and b"UVPNC-AX3-SUPERVISOR-1" in binary, "Wrong panel")
    check(b"uvpnc-diagnostics-v1" in engine and b"uvpnc-trace" in binary, "Diagnostics build required")
    updates = {
        PANEL: (row["panel_sha256"], binary),
        "mihomo": (row["core_sha256"], engine),
        STAMP: (sha(b"0.77b\n"), (VERSION+"\n").encode()),
    }
    packed, fingerprints, sizes = layer(raw, updates)
    created = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    config["created"] = created
    config["config"]["Labels"].update({"org.opencontainers.image.version": VERSION,
                                       "org.opencontainers.image.revision": revision})
    config["history"].append({"created":created, "created_by":"Universal VPN Core "+VERSION, "empty_layer":True})
    output.mkdir(parents=True, exist_ok=False)
    path = output/NAME
    image_id = package(path, layout, index, manifest, config, packed)
    archive = path.read_bytes()
    result = dict(row, version=VERSION, base_sha256=pins[NAME], bytes=len(archive),
                  image_id=image_id, panel_sha256=sha(binary), core_sha256=sha(engine),
                  sizes=sizes, sha256=sha(archive))
    *headers, content = unpack(archive, result)
    check(headers == [layout,index,manifest,config], "Unexpected OCI metadata")
    _, _, measured = layer(content, updates, fingerprints)
    check(measured == sizes, "Rootfs verification failed")
    info = dict(source, version=VERSION, source_commit=revision, created=created, images={NAME:result},
                experimental=True, core_patch="patches/mihomo-client-dns.patch",
                core_patches=["patches/mihomo-client-dns.patch", "patches/mihomo-protocol-totals.patch",
                              "patches/mihomo-diagnostics.patch"])
    (output/"BUILD-INFO.json").write_bytes((json.dumps(info, indent=2)+"\n").encode())
    (output/"SHA256SUMS").write_bytes("".join(
        f"{sha((output/f).read_bytes())}  {f}\n" for f in ["BUILD-INFO.json",NAME]).encode())
    print(VERSION, image_id, len(archive), sha(archive))


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ["base", "panel", "core", "output"]:
        cli.add_argument("--"+key, type=Path, required=True)
    cli.add_argument("--revision", required=True)
    build(**vars(cli.parse_args()))
