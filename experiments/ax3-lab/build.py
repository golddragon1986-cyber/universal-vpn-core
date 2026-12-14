#!/usr/bin/env python3
"""Build a standalone ARM64 lab image. Never read or package a live data directory."""
import argparse
import gzip
import io
import json
from pathlib import Path
import runpy
import struct
import tarfile
import tempfile

from fixtures import fixtures

HERE = Path(__file__).resolve().parent
oci = runpy.run_path(str(HERE.parents[1] / "scripts/build-compact-image.py"))
sha, append, read_blob, descriptor, blob_name, encode = (
    oci[key] for key in ("sha", "append", "read_blob", "descriptor", "blob_name", "json_bytes")
)
BASE_HASH = "2b861521c4d1b8010e03341f3b800dc2209a8258dbee85db77eadc239717cadb"
CORE_HASH = "20d3b92a7645c3c34c7410f23d1e2d7473c18e48ad14809f0ff3d52e4044c3f8"
RUST = HERE / "rust/target/aarch64-unknown-linux-musl/release/uvpnc-lab"


def static_elf(data):
    oci["verify_elf"](data)
    offset = struct.unpack_from("<Q", data, 32)[0]
    width, count = struct.unpack_from("<HH", data, 54)
    if not count or any(struct.unpack_from("<I", data, offset + i*width)[0] == 3 for i in range(count)):
        raise ValueError("Expected standalone ARM64 ELF without an interpreter")
    return data


def build(base, runner, dest):
    if sha(base.read_bytes()) != BASE_HASH:
        raise ValueError("Expected the unmodified standard ARM64 0.72b image")
    with tarfile.open(base) as src:
        layout = src.extractfile("oci-layout").read()
        index = json.load(src.extractfile("index.json"))
        ref, = index["manifests"]
        manifest = json.loads(read_blob(src, ref))
        layer, = manifest["layers"]
        config = json.loads(read_blob(src, manifest["config"]))
        source = read_blob(src, layer)
    payload = {"lab/runner": static_elf(runner.read_bytes()), "lab/uvpnc-lab": static_elf(RUST.read_bytes())}
    with tarfile.open(fileobj=io.BytesIO(source), mode="r:gz") as root:
        for name in ("mihomo", "bin/busybox", "lib/ld-musl-aarch64.so.1", "etc/ssl/certs/ca-certificates.crt"):
            payload[name] = root.extractfile(name).read()
    assert sha(static_elf(payload["mihomo"])) == CORE_HASH
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w", format=tarfile.GNU_FORMAT) as out:
        for name in ("bin", "lib", "tmp", "root", "run", "etc", "etc/ssl", "etc/ssl/certs",
                     "dev", "proc", "sys", "lab", "lab/runtime", "lab/case", "lab/profile-a", "lab/profile-b"):
            directory = tarfile.TarInfo(name)
            directory.type = tarfile.DIRTYPE
            directory.mode = 0o700 if name.startswith("lab") else 0o755
            out.addfile(directory)
        for name, value in payload.items():
            append(out, name, value, 0o644 if name.endswith(".crt") else 0o755)
        link = tarfile.TarInfo("bin/sh")
        link.type, link.linkname, link.mode = tarfile.SYMTYPE, "busybox", 0o777
        out.addfile(link)
        append(out, "etc/passwd", b"root:x:0:0:root:/root:/bin/sh\n")
        append(out, "etc/group", b"root:x:0:\n")
        for name, data in fixtures().items():
            append(out, f"lab/{name}.json", encode(data), 0o600)
    config["config"] = {
        "Entrypoint": ["/lab/runner"], "WorkingDir": "/lab",
        "Env": ["PATH=/bin", "HOME=/root", "GOMEMLIMIT=64MiB", "GOGC=50"],
        "Labels": {"org.opencontainers.image.title": "UvpnC isolated ARM64 lab",
                   "org.opencontainers.image.version": "0.72b-lab"},
    }
    config["history"] = [{"created_by": "UvpnC lab assembly from pinned 0.72b"}]
    config["rootfs"]["diff_ids"] = ["sha256:" + sha(raw.getvalue())]
    packed = gzip.compress(raw.getvalue(), compresslevel=5, mtime=0)
    manifest["layers"] = [descriptor(layer, packed)]
    manifest["config"] = descriptor(manifest["config"], encode(config))
    index["manifests"] = [descriptor(ref, encode(manifest))]
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as temp:
        path = Path(temp) / "image.tar"
        with tarfile.open(path, mode="w", format=tarfile.GNU_FORMAT) as out:
            append(out, "oci-layout", layout)
            append(out, "index.json", encode(index))
            for blob in (encode(manifest), encode(config), packed):
                append(out, blob_name("sha256:" + sha(blob)), blob)
        with tarfile.open(path) as check:
            meta = json.loads(read_blob(check, json.load(check.extractfile("index.json"))["manifests"][0]))
            conf = json.loads(read_blob(check, meta["config"]))
            verified = gzip.decompress(read_blob(check, meta["layers"][0]))
            assert conf["rootfs"]["diff_ids"] == ["sha256:" + sha(verified)]
        with tarfile.open(fileobj=io.BytesIO(verified)) as files:
            fs = sum(((m.size+4095)//4096)*4096 if m.isfile() else 4096 if m.isdir() else 0 for m in files)
        path.replace(dest)
    print(json.dumps({"bytes": dest.stat().st_size, "estimated_fs_bytes": fs,
                      "sha256": sha(dest.read_bytes()), "payload": {k: len(v) for k, v in payload.items()}}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", type=Path)
    parser.add_argument("runner", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    build(args.base, args.runner, args.output)
