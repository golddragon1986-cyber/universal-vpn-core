#!/usr/bin/env python3
"""Build a clean UvpnC rootfs inside a disposable native Alpine guest."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import tarfile
import tempfile
from urllib.request import urlopen

from xtables_076 import package

HERE = Path(__file__).resolve().parent
DIST = "https://dl-cdn.alpinelinux.org/alpine/v3.25"
PACKAGES = json.loads((HERE / "packages_076.json").read_text())
ARCH = {"armv7": "armv7", "arm64": "aarch64"}
WORLD = ("alpine-baselayout alpine-keys alpine-release apk-tools busybox busybox-binsh "
         "ca-certificates iptables musl-utils nftables ssl_client tzdata").split()


def world(arch):
    return sorted(WORLD + (["iptables-legacy"] if arch == "arm64" else []))


def inputs(cache, arch, fetch=False):
    repo = ARCH[arch]
    paths = []
    for name, digest in PACKAGES[repo].items():
        if Path(name).name != name or not name.endswith(".apk"):
            raise ValueError(name)
        path = cache / repo / name
        if fetch and not path.exists():
            path.parent.mkdir(parents=True, exist_ok=True)
            with urlopen(f"{DIST}/main/{repo}/{name}", timeout=90) as request:
                data = request.read()
            if hashlib.sha256(data).hexdigest() != digest:
                raise ValueError("Invalid download: " + name)
            path.write_bytes(data)
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise ValueError("Wrong APK checksum: " + name)
        paths.append(path)
    return paths


def install(root, keys, packages, arch):
    root.mkdir()
    subprocess.run(["apk", "--keys-dir", keys, "--no-network", "--no-cache",
                    "--repositories-file", "/dev/null", "--no-scripts", "--root", root,
                    "--initdb", "add", *packages], check=True)
    # Local APK arguments cause hash pins for every package. Restore the release's
    # explicit root set so subsequent apk operations can resolve dependencies.
    (root / "etc/apk/world").write_text("\n".join(world(arch)) + "\n")


def finish(root):
    # Only signed hooks from the pinned packages run, in the disposable guest.
    for d in ("tmp", "root", "run/lock", "proc", "dev", "sys", "etc/mihomo",
              "usr/local/bin", "usr/local/lib/mihomo-panel"):
        (root / d).mkdir(parents=True, exist_ok=True)
    (root / "tmp").chmod(0o1777)
    null = root / "dev/null"
    if not null.exists():
        os.mknod(null, stat.S_IFCHR | 0o666, os.makedev(1, 3))
    if not null.is_char_device() or null.stat().st_rdev != os.makedev(1, 3):
        raise ValueError("Invalid /dev/null in new rootfs")
    try:
        with tarfile.open(root / "lib/apk/db/scripts.tar.gz") as t:
            for name, kind in (("busybox", "post-install"), ("alpine-baselayout", "pre-install"),
                               ("alpine-baselayout", "post-install"), ("busybox", "trigger"),
                               ("ca-certificates", "trigger")):
                script, = (m for m in t if m.name.startswith(name+"-") and m.name.endswith("."+kind))
                subprocess.run(["chroot", root, "/bin/busybox", "sh", "-s", "--",
                                "/bin", "/usr/bin", "/sbin", "/usr/sbin"],
                               input=t.extractfile(script).read(), check=True)
    finally:
        null.unlink()
    shadow = root / "etc/shadow"
    shadow.write_bytes(shadow.read_bytes().replace(b"root::", b"root:!:"))
    os.chown(shadow, 0, 0)
    shadow.chmod(0o600)
    (root / "etc/apk/repositories").write_text(f"{DIST}/main\n{DIST}/community\n")
    (root / "etc/resolv.conf").write_text("nameserver 1.1.1.1\n")
    if (root / "etc/alpine-release").read_text().strip() != "3.25.1":
        raise ValueError("Unexpected Alpine release")
    if not (root / "usr/bin/wget").is_symlink() or not (root / "sbin/ip").is_symlink():
        raise ValueError("BusyBox installation failed")
    for entry in ("var/log/apk.log", "etc/group-", "etc/passwd-", "etc/shadow-"):
        (root / entry).unlink(missing_ok=True)


def build(cache, arch, output):
    if os.getuid() or subprocess.check_output(["apk", "--print-arch"]).decode().strip() != ARCH[arch]:
        raise RuntimeError("Run as root inside a disposable Alpine guest matching the target")
    packages = inputs(cache, arch)
    with tempfile.TemporaryDirectory() as d:
        work = Path(d)
        keys = work / "keys"
        shutil.copytree("/etc/apk/keys", keys)
        root = work / "root"
        if arch == "arm64":
            stock = work / "stock"
            install(stock, keys, packages, arch)
            local = package(stock, work, keys)
            packages = [local if p.name == "iptables-1.8.13-r0.apk" else p for p in packages]
        install(root, keys, packages, arch)
        # Trust only the distribution keys from the clean build guest.
        dest = root / "etc/apk/keys"
        dest.mkdir(parents=True, exist_ok=True)
        for key in Path("/etc/apk/keys").glob("*.pub"):
            if not (dest / key.name).exists():
                shutil.copyfile(key, dest / key.name)
        if arch == "arm64" and "UvpnC 4K ELF layout" not in (root / "lib/apk/db/installed").read_text():
            raise ValueError("Custom iptables was not installed")
        finish(root)
        with tarfile.open(output, "x:gz", format=tarfile.GNU_FORMAT) as t:
            t.add(root, arcname=".")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("arch", choices=ARCH)
    cli.add_argument("cache", type=Path)
    group = cli.add_mutually_exclusive_group(required=True)
    group.add_argument("--fetch", action="store_true")
    group.add_argument("--out", type=Path)
    args = cli.parse_args()
    if args.fetch:
        inputs(args.cache.resolve(), args.arch, fetch=True)
    else:
        build(args.cache.resolve(), args.arch, args.out)
