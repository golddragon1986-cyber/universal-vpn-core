"""Verified Alpine upgrades for the 0.98b images built from the 0.91b rootfs."""
import argparse
import gzip
import io
import json
from pathlib import Path
import tarfile

from build_veth_preview import check, sha, verified


PINS = json.loads(Path(__file__).with_name("packages_098.json").read_bytes())
ARCH = {"armv7": "armv7", "arm64": "aarch64", "386": "x86", "amd64": "x86_64"}
DATABASE = "lib/apk/db/installed"


def inventory(data):
    packages = {}
    for record in data.decode().strip().split("\n\n"):
        fields = {line[0]: line[2:] for line in record.splitlines() if line.startswith(("P:", "V:"))}
        check(fields["P"] not in packages, "Duplicate Alpine package")
        packages[fields["P"]] = fields["V"]
    return packages


def capture(cpu, root, inputs):
    """Recreate a pinned archive from an offline upgraded rootfs, never the running host."""
    pin = PINS[cpu]
    check(root.is_dir() and root.resolve().parent != root.resolve(), "Use a separate build root")
    check((root / "etc/apk/arch").read_text().strip() == ARCH[cpu], "Wrong rootfs architecture")
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w", format=tarfile.GNU_FORMAT) as tar:
        for name in sorted(pin["old_files"]):
            source = root / name
            check(source.is_file() and not source.is_symlink() and source.resolve().is_relative_to(root.resolve()),
                  f"Not a regular rootfs file: {name}")
            data = source.read_bytes()
            member = tarfile.TarInfo(name)
            member.mode = 0o644 if name.startswith("lib/apk/db/") else 0o755
            member.size = len(data)
            tar.addfile(member, io.BytesIO(data))
    payload = gzip.compress(buf.getvalue(), compresslevel=9, mtime=0)
    check(sha(payload) == pin["sha256"], f"Unexpected Alpine archive for {cpu}")
    target = inputs / "alpine-0.98b" / (cpu + ".tar.gz")
    target.parent.mkdir(exist_ok=True, parents=True)
    with target.open("xb") as f:
        f.write(payload)


def load_bases(inputs):
    """Only replace known regular files. layer() independently checks the old files."""
    updates = {}
    versions = {}
    for cpu, arch in ARCH.items():
        pin = PINS[cpu]
        check(pin["apk_arch"] == arch, f"Wrong APK architecture for {cpu}")
        source = inputs / "alpine-0.98b" / (cpu + ".tar.gz")
        payload = verified(source, pin["sha256"])
        changed = {}
        with tarfile.open(fileobj=io.BytesIO(payload), mode="r:gz") as archive:
            for entry in archive:
                path = entry.name
                check(entry.isfile() and path in pin["old_files"] and path not in changed,
                      f"Unexpected Alpine replacement for {cpu}: {path}")
                changed[path] = pin["old_files"][path], archive.extractfile(entry).read()
        check(changed.keys() == pin["old_files"].keys(), f"Incomplete Alpine update for {cpu}")
        packages = inventory(changed[DATABASE][1])
        check(packages == pin["installed"], f"Wrong APK inventory for {cpu}")
        for name, version in pin["upgraded"].items():
            check(packages[name] == version and f"{name}-{version}.apk" in pin["packages"],
                  f"Missing upgrade pin for {cpu}/{name}")
            versions[name] = version
        updates[cpu] = changed
    for cpu in ARCH:
        check(all(PINS[cpu]["installed"].get(k) == v for k, v in versions.items()),
              f"Alpine baseline mismatch for {cpu}")
    return updates, versions


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--inputs", type=Path, required=True)
    cli.add_argument("--capture", choices=ARCH)
    cli.add_argument("--root", type=Path)
    args = cli.parse_args()
    if bool(args.capture) != bool(args.root):
        cli.error("--capture and --root must be used together")
    if args.capture:
        capture(args.capture, args.root, args.inputs)
    else:
        print(json.dumps(load_bases(args.inputs)[1], sort_keys=True))
