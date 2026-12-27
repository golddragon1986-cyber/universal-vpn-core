#!/usr/bin/env python3
"""Build a local ARM64 NAND image, keeping the 0.91b rootfs and both ABIs."""
import argparse
import json
from pathlib import Path
import re
import struct
import tempfile

from build_veth_preview import PANEL, check, layer, package, sha, unpack, verified

SUMS = "cb3ce1279df10f705232c6eda36063ecacfb9176f07840b3f39aac39bef7cf9b"
IMAGE = "universal-vpn-core-arm64.tar"
ASSETS = ("LICENSE.mihomo", "LICENSE.zstd", "mihomo-1.19.36-uvpnc-source.zip")
# Keep normal inlining on the packet path and in the runtime. No feature tags
# are removed from the original build. Later -gcflags take precedence in Go.
HOT = """
github.com/metacubex/mihomo/common/net github.com/metacubex/mihomo/common/pool
github.com/metacubex/mihomo/tunnel/statistic github.com/metacubex/mihomo/tunnel
github.com/metacubex/mihomo/transport/vless github.com/metacubex/mihomo/adapter/inbound
github.com/metacubex/sing/common/buf github.com/metacubex/sing/common/bufio
github.com/metacubex/sing/common/network crypto/aes crypto/cipher crypto/internal/fips140/aes
crypto/internal/fips140/aes/gcm internal/poll net/netip io sync/atomic runtime net syscall
crypto/tls sync golang.org/x/sys/unix golang.org/x/crypto/chacha20poly1305
""".split()
GCFLAGS = ["-gcflags=all=-l", *("-gcflags=" + package_name + "=" for package_name in HOT)]


def binary(path, digest, markers):
    body = verified(path, digest)
    check(body[:7] == b"\x7fELF\x02\x01\x01" and len(body) >= 4096
          and struct.unpack_from("<H", body, 18)[0] == 183
          and b"UPX!" not in body[:4096] and all(x in body for x in markers),
          f"Expected an unpacked UvpnC ARM64 executable: {path}")
    return body


def build(base, output, panel, panel_sha256, core, core_sha256, revision):
    check(not output.exists() and not output.is_symlink(), "Choose a new output directory")
    check(re.fullmatch(r"[a-f0-9]{40}", revision), "Expected a full source revision")
    pins = {line[66:]: line[:64] for line in verified(base / "SHA256SUMS", SUMS).decode().splitlines()}
    old = json.loads(verified(base / "BUILD-INFO.json", pins["BUILD-INFO.json"]))["images"][IMAGE]
    check(old["version"] == "0.91b" and old["platform"] == "linux/arm64"
          and old["sha256"] == pins[IMAGE], "Unexpected 0.91b baseline")
    ui = binary(panel, panel_sha256, [b"UVPNC-RAM-1", b"native-ram-abi", b"0.91b"])
    engine = binary(core, core_sha256, [b"v1.19.36", b"uvpnc-redir-halfclose30-v1"])
    layout, index, manifest, config, raw = unpack(verified(base / IMAGE, pins[IMAGE]), old)
    updates = {PANEL: (old["panel_sha256"], ui), "mihomo": (old["core_sha256"], engine)}
    payload, proof, sizes = layer(raw, updates)
    del raw
    check(sizes["blocks_4k"] < old["sizes"]["blocks_4k"], "Compact build did not save space")
    sizes.update(core=len(engine), panel=len(ui))
    config["config"]["Labels"].update({"io.uvpnc.build": "nand-ram-local",
                                        "org.opencontainers.image.revision": revision})
    output.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        dest = Path(tmp) / "nand"
        dest.mkdir()
        image_id = package(dest / IMAGE, layout, index, manifest, config, payload)
        body = (dest / IMAGE).read_bytes()
        record = dict(old, image_id=image_id, source_image_id=old["image_id"], base_sha256=old["sha256"],
                      layer_sha256=manifest["layers"][0]["digest"][7:], bytes=len(body), sha256=sha(body),
                      rootfs_bytes=len(payload), sizes=sizes, panel_sha256=sha(ui), core_sha256=sha(engine))
        *actual, check_raw = unpack(body, record)
        check(actual == [layout, index, manifest, config], "Unexpected OCI metadata")
        layer(check_raw, updates, proof)
        for name in ASSETS:
            (dest / name).write_bytes(verified(base / name, pins[name]))
        info = dict(version="0.91b", build="nand-ram-local", component_updates=False,
                    source_commit=revision, rust_release_opt_level="z", images={IMAGE: record})
        go = json.loads(verified(base / "MIHOMO-BUILD-INFO.json", pins["MIHOMO-BUILD-INFO.json"]))
        go = {key: go[key] for key in ("version", "source", "commit", "archive", "tags", "ldflags",
                                        "go", "common_patches", "extra_except_armv7")}
        go.update(gcflags=GCFLAGS, target="linux/arm64", goarm64="v8.0", sha256=sha(engine))
        for name, meta in (("MIHOMO-BUILD-INFO.json", go), ("BUILD-INFO.json", info)):
            (dest / name).write_bytes((json.dumps(meta, indent=2) + "\n").encode())
        sums = "".join(f"{sha(p.read_bytes())}  {p.name}\n" for p in sorted(dest.iterdir()))
        (dest / "SHA256SUMS").write_bytes(sums.encode())
        dest.rename(output)
    print(json.dumps(record, indent=2))


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("base", "output", "panel", "core"):
        cli.add_argument("--" + key, type=Path, required=True)
    for key in ("panel-sha256", "core-sha256", "revision"):
        cli.add_argument("--" + key, required=True)
    build(**vars(cli.parse_args()))
