"""Build ARM64 and ARMv7 Rust images with or without the compatibility service, without mounted user data."""
import argparse
from dataclasses import dataclass
import gzip
import io
import json
from pathlib import Path
import posixpath
import struct
import tarfile
import tempfile

from build import BASE_HASH, CORE_HASH, HERE, RUST, append, blob_name, descriptor, encode, oci, read_blob, sha
from stage_update import check_static


@dataclass(frozen=True)
class Target:
    base_hash: str
    original_core: str
    rust: Path
    loader: str
    platform: str


TARGETS = {
    "arm64": Target(BASE_HASH, CORE_HASH, RUST, "lib/ld-musl-aarch64.so.1", "linux/arm64"),
    "armv7": Target("c346f151d5acb5040b2384bc442e8d9b44e5b664ce5ea08fd9c9c21298ab5ca3",
                    "9cb93dc8b114e1af42dd66dfc199870eb38d5a7f1d0748295254b4f760b2de1b",
                    HERE / "rust/target/armv7-unknown-linux-musleabihf/release/uvpnc-lab",
                    "lib/ld-musl-armhf.so.1", "linux/arm/v7"),
}


def platform_name(config):
    return "/".join(config[k] for k in ("os", "architecture", "variant") if config.get(k))


PACKAGE = "usr/local/lib/mihomo-panel/"
EXE = "usr/local/bin/uvpnc-lab"

ENTRY = "usr/local/bin/native-entrypoint.sh"
APK_DB = "lib/apk/db/installed"
APK_WORLD = "etc/apk/world"
PACKAGE_KEEP = {PACKAGE + "VERSION", PACKAGE + "THIRD-PARTY-NOTICES.md"}
NATIVE_ENV = ["UVPNC_NATIVE=1", "GOGC=50"]


def legacy(name):
    """Also check symlink targets and unowned files in the original image."""
    name = name.lstrip("/")
    if name.startswith(PACKAGE):
        return name not in PACKAGE_KEEP
    return ("python" in name.lower() or "__pycache__" in name or name.startswith("usr/bin/pydoc")
            or name.endswith((".py", ".pyc", ".pyo", ".pyz", ".pyi", ".pyd")))


# Lean images are replaced as a unit. Retain the complete trust bundle, OpenSSL,
# all xtables extensions, nftables, BusyBox and both named time zones.
LEAN_DROP = {"apk-tools", "alpine-keys", "libapk", "ca-certificates", "ethtool",
             "gdbm", "libbz2", "libexpat", "libffi", "libgcc", "libpanelw", "libpcap",
             "libstdc++", "mpdecimal", "scanelf", "sqlite-libs", "tcpdump", "xz-libs", "zlib"}
CA_BUNDLE = "etc/ssl/certs/ca-certificates.crt"
TZ_ROOT = "usr/share/zoneinfo/"


def lean_excluded(name):
    if name.startswith(TZ_ROOT):
        return name[len(TZ_ROOT):] not in {"Etc", "Europe", "UTC", "Etc/UTC", "Europe/Moscow"}
    if name.startswith("etc/ssl/certs/"):
        return name != CA_BUNDLE
    return any(name == path or name.startswith(path + "/") for path in
               ("etc/apk", "lib/apk", "usr/share/apk", "var/cache/apk", "usr/share/ca-certificates",
                "etc/ca-certificates"))


def elf_dependencies(body):
    """Read ELF64 little-endian PT_INTERP and DT_NEEDED from the pinned ARM64 layer."""
    if body[:4] != b'\x7fELF':
        return set()
    if body[4:6] != b'\x02\x01' or struct.unpack_from('<H', body, 18)[0] != 183:
        raise ValueError("Unexpected ELF architecture")
    phoff = struct.unpack_from('<Q', body, 32)[0]
    width, count = struct.unpack_from('<HH', body, 54)
    loads, needed, deps = [], [], set()
    strings = None
    for i in range(count):
        kind, _, start, vaddr, _, size = struct.unpack_from('<IIQQQQ', body, phoff + width * i)
        if kind == 1:  # PT_LOAD
            loads.append((vaddr, vaddr + size, start))
        if kind == 3:  # PT_INTERP
            deps.add(body[start:start+size].rstrip(b'\0').decode())
        if kind == 2:  # PT_DYNAMIC
            for tag, value in struct.iter_unpack('<QQ', body[start:start+size]):
                if tag == 0:
                    break
                if tag == 1:
                    needed.append(value)
                if tag == 5:
                    strings = value
    if needed:
        first = next(file_offset + strings - lo for lo, hi, file_offset in loads if lo <= strings < hi)
        for offset in needed:
            pos = first + offset
            deps.add(body[pos:body.index(b'\0', pos)].decode())
    return deps


def verify_lean(files, conf):
    entries = {item.name: item for item in files}

    def resolve(name):
        seen = set()
        while True:
            if name in seen or name not in entries:
                raise ValueError(f"Unresolved link or missing dependency: {name}")
            seen.add(name)
            item = entries[name]
            if not (item.issym() or item.islnk()):
                return item
            root = posixpath.dirname(name) if item.issym() else ""
            name = posixpath.normpath(posixpath.join(root, item.linkname)).lstrip("/")

    def executable(name):
        item = resolve(name.lstrip("/"))
        if not item.isfile() or not (item.mode & 0o111):
            raise ValueError("Missing executable: " + name)

    for name in (ENTRY, EXE, "mihomo", "bin/sh", "bin/date", "bin/hostname", "bin/kill", "bin/sleep",
                 "sbin/ip", "usr/bin/wget", "usr/bin/ssl_client", "usr/sbin/nft", "usr/sbin/iptables-legacy",
                 "usr/sbin/ip6tables-legacy", "usr/sbin/iptables", "usr/sbin/ip6tables"):
        executable(name)
    if "TZ=Europe/Moscow" not in conf["config"]["Env"] or "sbin/apk" in entries:
        raise ValueError("Unexpected lean image settings")
    for zone in ("Europe/Moscow", "UTC", "Etc/UTC"):
        entry = resolve(TZ_ROOT + zone)
        if not entry.mode & 0o444 or files.extractfile(entry).read(4) != b"TZif":
            raise ValueError("Missing time zone: " + zone)
    # Pinned CA bundle contains all 118 roots in the individual Mozilla files.
    if resolve("etc/ssl/cert.pem").name != CA_BUNDLE or not entries[CA_BUNDLE].mode & 0o444 or (
            sha(files.extractfile(CA_BUNDLE).read()) != "5961c0a3c65459931c023e0075c09733f09aea4ca439cb85bc4a08bb4f3f568b"):
        raise ValueError("Unexpected root certificate bundle")
    count = 0
    for name, item in entries.items():
        if lean_excluded(name):
            raise ValueError("Unexpected lean image path: " + name)
        if item.issym() or item.islnk():
            # Provided by procfs at runtime.
            if (name, item.linkname) != ("etc/mtab", "../proc/mounts"):
                resolve(name)
        elif item.isfile():
            stream = files.extractfile(item)
            head = stream.read(4)
            if head.startswith(b"#!"):
                executable((head[2:] + stream.readline(256)).split()[0].decode())
            if head != b"\x7fELF":
                continue
            count += 1
            for dep in elf_dependencies(head + stream.read()):
                if dep.startswith("/"):
                    executable(dep)
                else:
                    found = next((p + dep for p in ("lib/", "usr/local/lib/", "usr/lib/") if p + dep in entries), None)
                    if not found or not resolve(found).mode & 0o444:
                        raise ValueError(f"Unresolved ELF dependency {dep} in {name}")
    return {"elf_count": count, "regular_bytes": sum(m.size for m in entries.values() if m.isfile()),
            "estimated_fs_bytes": sum(((m.size + 4095) // 4096) * 4096 if m.isfile() else
                                      4096 if m.isdir() else 0 for m in entries.values())}


def native_packages(src, *, lean=False):
    # The pinned image uses APK's v2 installed database. Drop all files owned
    # by the Python origin, including its non-Python launchers and metadata.
    remaining = []
    packages, files = set(), set()
    for record in src.extractfile(APK_DB).read().decode().strip().split("\n\n"):
        lines = record.splitlines()
        package = next(line[2:] for line in lines if line.startswith("P:"))
        if "o:python3" not in lines and not (lean and package in LEAN_DROP):
            remaining.append(record)
            continue
        packages.add(package)
        directory = ""
        for line in lines:
            if line.startswith("F:"):
                directory = line[2:]
            if line.startswith("R:"):
                files.add((directory + "/" + line[2:]).lstrip("/"))
    if "python3" not in packages or "usr/bin/python3" not in files:
        raise ValueError("Unexpected Python package layout")
    if lean:
        return files, {}
    world = src.extractfile(APK_WORLD).read().decode().splitlines()
    return files, {APK_DB: ("\n\n".join(remaining) + "\n\n").encode(),
                   APK_WORLD: "".join(name + "\n" for name in world if name not in packages).encode()}


def verify_native(files, conf, removed, *, lean=False, core_hash=CORE_HASH, arch='arm64'):
    names = set(files.getnames())
    required = {EXE, ENTRY, "mihomo", "etc/mihomo", "etc/alpine-release", "bin/busybox", "bin/sh",
                TARGETS[arch].loader, "sbin/ip", "usr/sbin/nft",
                "etc/ssl/certs/ca-certificates.crt", *PACKAGE_KEEP}
    if not lean:
        required.add("sbin/apk")
    absent = required - names
    forbidden = {m.name for m in files if m.name in removed or legacy(m.name)
                 or legacy(m.linkname) or m.name.startswith("etc/mihomo/")}
    if absent or forbidden:
        raise ValueError(f"Native layer missing {sorted(absent)} or contains {sorted(forbidden)}")
    if not lean and any(b"python" in files.extractfile(name).read().lower() for name in (APK_DB, APK_WORLD)):
        raise ValueError("Python entries remain in APK state")
    assert lean or b"pyc" not in files.extractfile(APK_WORLD).read().splitlines()
    if platform_name(conf) != TARGETS[arch].platform:
        raise ValueError("Unexpected OCI platform")
    if files.extractfile("etc/apk/arch").read().strip() != (b"armv7" if arch == "armv7" else b"aarch64"):
        raise ValueError("Alpine package architecture does not match the image")
    for item in files:
        if item.isfile():
            with files.extractfile(item) as stream:
                head = stream.read(20)
            if head.startswith(b"\x7fELF"):
                oci["verify_elf"](head, arch)
    if [m.name for m in files if m.isfile() and posixpath.basename(m.name) == "mihomo"] != ["mihomo"]:
        raise ValueError("Expected exactly one Mihomo executable")
    alias = files.getmember("usr/local/bin/mihomo")
    if not alias.issym() or alias.linkname != "/mihomo":
        raise ValueError("Invalid Mihomo symlink")
    core = files.getmember("mihomo")
    if not core.isfile() or not core.mode & 0o111 or sha(files.extractfile(core).read()) != core_hash:
        raise ValueError("Unexpected /mihomo executable or SHA-256 in output archive")
    assert conf["config"]["Entrypoint"] == ["/bin/sh", "/" + ENTRY]
    assert set(NATIVE_ENV) <= set(conf["config"]["Env"])
    assert files.getmember(ENTRY).mode & 0o111 and files.getmember(EXE).mode & 0o111
    assert files.extractfile(ENTRY).read() == (HERE / "native-entrypoint.sh").read_bytes().replace(b"\r\n", b"\n")


def assemble(base, dest, *, native=False, lean=False, mihomo=None, release=None, upx=None, arch="arm64"):
    target = TARGETS[arch]
    if arch != "arm64" and (not native or lean):
        raise ValueError("ARMv7 requires the native panel with APK")
    if upx is not None and not release:
        raise ValueError("UPX packaging requires a verified native release")
    if release and (not native or lean or mihomo is None):
        raise ValueError("A local release requires native mode, APK and an explicit Mihomo binary")
    if lean and not native:
        raise ValueError("--lean requires --native")
    if mihomo is not None and not native:
        raise ValueError("--mihomo requires --native")
    core_hash = target.original_core
    size = {}
    if sha(base.read_bytes()) != target.base_hash:
        raise ValueError(f"Expected the pinned standard {arch} 0.72b image")
    with tarfile.open(base) as src:
        layout = src.extractfile("oci-layout").read()
        index = json.load(src.extractfile("index.json"))
        ref, = index["manifests"]
        manifest = json.loads(read_blob(src, ref))
        layer, = manifest["layers"]
        config = json.loads(read_blob(src, manifest["config"]))
        source = gzip.decompress(read_blob(src, layer))
    if platform_name(config) != target.platform or platform_name(ref["platform"]) != target.platform:
        raise ValueError("Base image platform mismatch")
    if config["rootfs"]["diff_ids"] != ["sha256:" + sha(source)]:
        raise ValueError("Invalid source layer")
    removed = set()
    panel = check_static(target.rust.read_bytes(), arch)
    if native:
        overlays = {EXE: panel, ENTRY: (HERE / "native-entrypoint.sh").read_bytes().replace(b"\r\n", b"\n")}
    else:
        vendor = HERE.parents[1] / 'vendor/panel'
        overlays = {EXE: panel, PACKAGE + "seed_lab.py": (HERE / "seed_lab.py").read_bytes(),
                    PACKAGE + "entrypoint.sh": (vendor / "entrypoint.sh").read_bytes(),
                    PACKAGE + "initialize.py": (vendor / "initialize.py").read_bytes()}
        for path in (vendor / "panel").iterdir():
            if path.is_file() and path.suffix in (".py", ".sh", ".html", ".js", ".css"):
                overlays[PACKAGE + "panel/" + path.name] = path.read_bytes()
    raw = io.BytesIO()
    with tarfile.open(fileobj=io.BytesIO(source), mode='r:') as src, tarfile.open(
            fileobj=raw, mode="w", format=tarfile.GNU_FORMAT) as out:
        if sha(check_static(src.extractfile("mihomo").read(), arch)) != target.original_core:
            raise ValueError("Unexpected core")
        if native:
            removed, metadata = native_packages(src, lean=lean)
            overlays.update(metadata)
            if mihomo is not None:
                overlays["mihomo"] = check_static(mihomo.read_bytes(), arch)
                core_hash = sha(overlays["mihomo"])
            if release:
                if core_hash != release["core_sha256"] or sha(overlays[EXE]) != release["panel_sha256"]:
                    raise ValueError(f"The release requires the tested {arch} binaries")
                if upx is not None:
                    # Only compress after validating both original executable hashes.
                    for name in (EXE, "mihomo"):
                        packed, tool = oci["pack_core"](overlays[name], upx, None, flags=("-7",), arch=arch)
                        if b"UPX!" not in packed[:4096]:
                            raise ValueError(f"Missing UPX header in {name}")
                        overlays[name] = packed
                    core_hash = sha(overlays["mihomo"])
                    size.update(upx=tool, upx_flags=["-7"], packed_core_sha256=core_hash,
                                packed_panel_sha256=sha(overlays[EXE]))
                overlays[PACKAGE + "VERSION"] = (release["version"] + "\n").encode()
                overlays[PACKAGE + "THIRD-PARTY-NOTICES.md"] = release["notices"]
                overlays["usr/share/LICENSE.mihomo"] = release["license"]
        for entry in src:
            name = entry.name
            if native and (name in removed or legacy(name) or (lean and lean_excluded(name))):
                continue
            if name not in overlays:
                out.addfile(entry, src.extractfile(entry) if entry.isfile() else None)
        if lean:
            # Target of Alpine's /var/lock symlink.
            lock = tarfile.TarInfo("run/lock")
            lock.type, lock.mode = tarfile.DIRTYPE, 0o755
            out.addfile(lock)
        for name, body in sorted(overlays.items()):
            if name not in (EXE, "mihomo"):
                body = body.replace(b"\r\n", b"\n")
            if name.endswith(".py"):
                compile(body, name, "exec")
            append(out, name, body, 0o755 if name in (EXE, "mihomo") or name.endswith(".sh") else 0o644)
    if native:
        settings = config["config"]
        settings["Entrypoint"] = ["/bin/sh", "/" + ENTRY]
        settings["Env"] = [value for value in settings["Env"] if value.startswith(("PATH=", "TZ="))] + NATIVE_ENV
        settings["Labels"].update({"org.opencontainers.image.title": "Universal VPN Core Rust Native EXP",
                                   "org.opencontainers.image.version": "0.72b-rust-native"})
        config["history"] = [{"created_by": "UvpnC native Rust panel from pinned 0.72b"}]
    else:
        config["config"]["Env"] += ["UVPNC_RUST_PANEL=1", "UVPNC_LAB_MERGE=1", "UVPNC_LAB_DEDUP=1"]
        config["config"]["Labels"].update({"org.opencontainers.image.title": "Universal VPN Core Rust EXP",
                                           "org.opencontainers.image.version": "0.72b-rust-lab"})
        config["history"] = [{"created_by": "UvpnC experimental panel from pinned 0.72b"}]
    if release:
        config["created"] = release["created"]
        settings["Labels"].update({"org.opencontainers.image.title": "Universal VPN Core",
                                   "org.opencontainers.image.version": release["version"],
                                   "org.opencontainers.image.revision": release["revision"]})
    if lean:
        settings["Labels"]["org.opencontainers.image.title"] = "Universal VPN Core Rust Native Lean EXP"
        settings["Labels"]["org.opencontainers.image.version"] = "0.72b-rust-native-lean"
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
            assert files.extractfile(EXE).read() == overlays[EXE]
            assert set(overlays) <= set(files.getnames())
            if native:
                verify_native(files, conf, removed, lean=lean, core_hash=core_hash, arch=arch)
                if release:
                    forbidden = {"xray", "sing-box", "openvpn", "wg", "wg-quick", "wireguard-go",
                                 "wireguard-tools", "wireguard-tools-wg", "wireguard-tools-wg-quick"}
                    packages = {line[2:] for line in files.extractfile(APK_DB).read().decode().splitlines()
                                if line.startswith("P:")}
                    paths = {posixpath.basename(path) for m in files for path in (m.name, m.linkname)}
                    extra = forbidden & (packages | paths)
                    if extra:
                        raise ValueError(f"Unexpected additional VPN clients: {sorted(extra)}")
                    if files.extractfile(PACKAGE + "VERSION").read().decode().strip() != release["version"]:
                        raise ValueError("Incorrect image version")
                if lean:
                    size = verify_lean(files, conf)
            else:
                modules = {m.name for m in files if m.name.startswith(PACKAGE + "panel/") and m.isfile()}
                for required in ("profile_geodata_cache.py", "manage_ru_blocked.py", "lab_core.py", "vpn_profile_policy.py"):
                    if PACKAGE + "panel/" + required not in modules:
                        raise RuntimeError("Missing panel module: " + required)
        path.replace(dest)
    result = {"bytes": dest.stat().st_size, "rust_bytes": len(overlays[EXE]),
              "sha256": sha(dest.read_bytes()), "mihomo_sha256": core_hash, "overlays": len(overlays), **size}
    print(json.dumps(result))
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--native", action="store_true", help="Build a Rust-only image for a fresh or preloaded native volume")
    parser.add_argument("--lean", action="store_true", help="With --native, omit APK, optional tools and extra zones")
    parser.add_argument("--mihomo", type=Path, help="With --native, replace /mihomo with a local static ARM executable without UPX")
    parser.add_argument("--arch", choices=TARGETS, default="arm64")
    args = parser.parse_args()
    if args.lean and not args.native:
        parser.error("--lean requires --native")
    if args.mihomo is not None and not args.native:
        parser.error("--mihomo requires --native")
    assemble(args.base, args.output, native=args.native, lean=args.lean, mihomo=args.mihomo, arch=args.arch)
