#!/usr/bin/env python3
"""Build a clean set of four single-layer RouterOS OCI archives on Linux."""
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
import subprocess
import tarfile
import tempfile
import time

from rootfs_076 import ARCH, HERE, DIST, world
from stage_update import check_binary

VERSION = "0.76b"
EPOCH = int(os.environ.get("SOURCE_DATE_EPOCH", time.time()))
CREATED = datetime.fromtimestamp(EPOCH, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
PANEL = "usr/local/bin/uvpnc-lab"
ENTRY = "usr/local/bin/native-entrypoint.sh"
LIB = "usr/local/lib/mihomo-panel/"
FLAGS = ["--best", "--lzma"]


def require(cond, msg):
    if not cond:
        raise ValueError(msg)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def encode(obj):
    return json.dumps(obj, sort_keys=True, separators=(",", ":")).encode()


def add(t, name, data, mode=0o644, old=None):
    entry = copy.copy(old) if old else tarfile.TarInfo(name)
    entry.name = name
    entry.mtime = EPOCH
    entry.uname = entry.gname = ""
    entry.pax_headers = {}
    if old is None:
        entry.mode = mode
    if entry.islnk():
        entry.type, entry.linkname = tarfile.REGTYPE, ""
    if data is not None:
        entry.size = len(data)
    t.addfile(entry, io.BytesIO(data) if data is not None else None)


def base(path, arch):
    files = {}
    with tarfile.open(path) as t:
        for m in t:
            name = m.name.removeprefix("./")
            if name in (".", "var/log/apk.log", "etc/group-", "etc/passwd-", "etc/shadow-"):
                continue
            require(name and name not in files and not name.startswith("/") and ".." not in name.split("/"), name)
            require(m.isdir() or m.issym() or m.isfile() or m.islnk(), name)
            require(not (name.startswith("etc/mihomo/") or name.endswith((".rsa", ".py", ".pyc"))
                         or name.startswith(("usr/lib/python", "usr/bin/python"))
                         or (not m.isdir() and name.split("/")[-1] in ("mihomo", "uvpnc-lab", "xray", "openvpn", "wg", "sing-box"))), name)
            files[name] = m, t.extractfile(m).read() if m.isfile() or m.islnk() else None
    require(files["etc/alpine-release"][1].strip() == b"3.25.1", "Wrong Alpine version")
    require(files["etc/apk/arch"][1].decode().strip() == ARCH[arch], "Wrong architecture")
    require(sorted(files["etc/apk/world"][1].decode().split()) == world(arch), "Wrong package set")
    require(files["etc/apk/repositories"][1].decode().splitlines() == [DIST+"/main", DIST+"/community"], "Repositories")
    require(sha(files["etc/ssl/certs/ca-certificates.crt"][1]) ==
            "5961c0a3c65459931c023e0075c09733f09aea4ca439cb85bc4a08bb4f3f568b", "CA certificates")
    require("etc/apk/keys/local.rsa.pub" not in files, "Local signing key in image")
    m, data = files["etc/shadow"]
    require((m.uid, m.gid, m.mode) == (0, 0, 0o600) and data.startswith(b"root:!:") and
            all(line.split(b":")[1].startswith((b"!", b"*")) for line in data.splitlines()), "Account policy")
    modules = [b for name, (m,b) in files.items() if name.startswith("usr/lib/xtables/") and m.isfile()]
    require(len(modules) == 115, "Missing xtables modules")
    if arch == "arm64":
        require(b"UvpnC 4K ELF layout" in files["lib/apk/db/installed"][1], "Wrong iptables build")
    for name in ("etc/mihomo", "sbin/apk", "bin/sh", "sbin/ip", "usr/bin/wget", "usr/sbin/nft",
                 "usr/sbin/iptables", "usr/sbin/ip6tables"):
        require(files[name][0].mode & 0o111, name)
    return files


def pack(tool, src):
    with tempfile.TemporaryDirectory() as work:
        (Path(work) / "input").write_bytes(src)
        for args in ([*FLAGS, "-o", "packed", "input"], ["-t", "packed"], ["-d", "-o", "restored", "packed"]):
            subprocess.run([tool, *args], cwd=work, check=True)
        require((Path(work) / "restored").read_bytes() == src, "UPX round trip failed")
        return (Path(work) / "packed").read_bytes()


def layer(files, version, binaries, license_text):
    notes = (f"Universal VPN Core {VERSION}\nAlpine Linux (see the APK database for package licenses)\n"
             "Mihomo v1.19.35, modified (GPLv3, see /usr/share/LICENSE.mihomo)\n"
             f"Source and build instructions: https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v{VERSION}\n"
             "Zstandard (BSD):\n")
    notices = (notes.encode() + (HERE / "LICENSE.zstd").read_bytes().replace(b"\r\n", b"\n")
               + b"\nThe ARM64 iptables package retains all extensions with a modified "
                 b"4 KiB ELF file layout (UvpnC, 2026-12-16).\n")
    files = files.copy()
    for path, body, mode in [
        (ENTRY, (HERE / "native-entrypoint.sh").read_bytes().replace(b"\r\n", b"\n"), 0o755),
        (PANEL, binaries["panel"], 0o755),
        ("mihomo", binaries["core"], 0o755),
        (LIB + "VERSION", (version + "\n").encode(), 0o644),
        (LIB + "THIRD-PARTY-NOTICES.md", notices, 0o644),
        ("usr/share/LICENSE.mihomo", license_text, 0o644),
    ]:
        entry = tarfile.TarInfo(path)
        entry.mode = mode
        files[path] = entry, body
    alias = tarfile.TarInfo("usr/local/bin/mihomo")
    alias.type, alias.linkname, alias.mode = tarfile.SYMTYPE, "/mihomo", 0o777
    files[alias.name] = alias, None
    output = io.BytesIO()
    with tarfile.open(fileobj=output, mode="w", format=tarfile.GNU_FORMAT) as t:
        for name, (m, data) in sorted(files.items()):
            add(t, name, data, old=m)
    return output.getvalue()


def oci(target, arch, version, revision, raw):
    platform = dict(os="linux", architecture="arm", variant="v7") if arch == "armv7" else dict(os="linux", architecture="arm64")
    labels = {"org.opencontainers.image.title": "Universal VPN Core",
              "org.opencontainers.image.version": version, "org.opencontainers.image.revision": revision}
    config = dict(Entrypoint=["/bin/sh", "/"+ENTRY], WorkingDir="/etc/mihomo", Labels=labels,
                  Env=["PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin", "TZ=Europe/Moscow",
                       "UVPNC_NATIVE=1", "GOGC=50"])
    image = dict(**platform, config=config, created=CREATED,
                 rootfs=dict(type="layers", diff_ids=["sha256:"+sha(raw)]),
                 history=[dict(created=CREATED, created_by=f"Universal VPN Core {VERSION} / Alpine 3.25.1 / Rust 1.100.1 / Go 1.27.5")])
    blobs = {}
    def desc(kind, data):
        digest = sha(data)
        blobs["blobs/sha256/"+digest] = data
        return dict(mediaType="application/vnd.oci.image."+kind, digest="sha256:"+digest, size=len(data))
    cfg = desc("config.v1+json", encode(image))
    root = desc("layer.v1.tar+gzip", gzip.compress(raw, compresslevel=9, mtime=0))
    manifest = desc("manifest.v1+json", encode(dict(schemaVersion=2, config=cfg, layers=[root],
                                                   mediaType="application/vnd.oci.image.manifest.v1+json")))
    manifest["platform"] = platform
    with tarfile.open(target, mode="x", format=tarfile.GNU_FORMAT) as t:
        add(t, "oci-layout", encode(dict(imageLayoutVersion="1.0.0")))
        add(t, "index.json", encode(dict(schemaVersion=2, manifests=[manifest])))
        for name, data in reversed(blobs.items()):
            add(t, name, data)
    return cfg["digest"].split(":")[1]


def build(args):
    tool = args.upx.resolve(strict=True)
    require(subprocess.check_output([tool, "--version"], text=True).splitlines()[0] == "upx 5.3.1", "Expected UPX 5.3.1")
    require(re.fullmatch("[0-9a-f]{40}", args.revision), "Expected full git revision")
    license_text = (args.core / "LICENSE").read_bytes()
    require(b"GNU GENERAL PUBLIC LICENSE" in license_text and b"Version 3" in license_text, "Missing GPLv3 license")
    info = dict(version=VERSION, created=CREATED, source_commit=args.revision, alpine="3.25.1",
                rust="1.100.1", go="1.27.5", mihomo="v1.19.35", arm64_page_kib=4,
                clean_install_required=True, additional_clients=[], images={})
    args.out.mkdir(parents=True, exist_ok=False)
    for arch in ARCH:
        base_path = args.input / f"base-{arch}.tgz"
        files = base(base_path, arch)
        programs = {"core": (args.core / f"mihomo-{arch}").read_bytes(),
                    "panel": (args.input / f"uvpnc-lab-{arch}").read_bytes()}
        check_binary("mihomo", programs["core"], arch)
        check_binary("panel", programs["panel"], arch)
        require(VERSION.encode() in programs["panel"], "Panel version does not match the release")
        for suffix in ("", "-upx"):
            version = VERSION + suffix
            target = args.out / f"universal-vpn-core-{arch}{suffix}.tar"
            item = dict(version=version, platform="linux/arm/v7" if arch=="armv7" else "linux/arm64",
                        base_sha256=sha(base_path.read_bytes()), panel_sha256=sha(programs["panel"]),
                        core_sha256=sha(programs["core"]))
            bins = programs
            if suffix:
                bins = {key: pack(tool, src) for key, src in programs.items()}
                item.update(upx="upx 5.3.1", upx_flags=FLAGS, packed_core_sha256=sha(bins["core"]),
                            packed_panel_sha256=sha(bins["panel"]))
            raw = layer(files, version, bins, license_text)
            image_id = oci(target, arch, version, args.revision, raw)
            item.update(bytes=target.stat().st_size, sha256=sha(target.read_bytes()), image_id=image_id)
            info["images"][target.name] = item
            print(target.name, image_id, flush=True)
    (args.out / "BUILD-INFO.json").write_text(json.dumps(info, indent=2)+"\n")
    sums = "".join(f"{sha(p.read_bytes())}  {p.name}\n" for p in sorted(args.out.iterdir()))
    (args.out / "SHA256SUMS").write_text(sums)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("input", "core", "upx", "out"):
        cli.add_argument(key, type=Path)
    cli.add_argument("--revision", required=True)
    build(cli.parse_args())
