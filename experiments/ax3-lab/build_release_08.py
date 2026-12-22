#!/usr/bin/env python3
"""Build Universal VPN Core 0.83b and the panel upgrade for stock 0.8b, 0.81b and 0.82b."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import io
import json
from pathlib import Path, PurePosixPath
import re
import subprocess
import tarfile
import tempfile

from build_release_076 import CREATED, FLAGS, pack
from build_release_077 import NOTICES, SCRIPTS
from build_veth_preview import (
    ASSETS, IMAGES, PANEL, PLATFORMS, STAMP, check, layer, package, sha, unpack, verified,
)
from stage_update import check_binary
from veth import render


VERSION = "0.83b"
PREPARE = "prepare-components-083.rsc"
BASE_VERSION = "0.77b"
BASE_SUMS = "53e17d96b479f3e46c60fc3e2e15656f2cb9bafc544baf1abcda215de6f86b69"
SOURCE = "mihomo-v1.19.35-uvpnc-source.tar.gz"
PATCHES = ("mihomo-client-dns.patch", "mihomo-protocol-totals.patch", "mihomo-diagnostics.patch")
BUILD_TAG = b"uvpnc-accounting-dns-v1+uvpnc-client-dns-v1+protocol-totals-v1+uvpnc-diagnostics-v1"
PROGRAMS = {"panel": "uvpnc-lab", "core": "mihomo"}


def regular(path):
    check(path.is_file() and not path.is_symlink(), f"Not a regular file: {path}")
    return path.read_bytes()


def sums(data):
    result = {}
    for line in data.decode().splitlines():
        check(re.fullmatch(r"[a-f0-9]{64}  .+", line) and line[66:] not in result, "Invalid SHA-256 list")
        result[line[66:]] = line[:64]
    return result


def source_archive(folder, license_text, programs):
    """Match the GPL archive to the uncompressed executables. Never extract or run input code."""
    data = regular(folder / SOURCE)
    root = SOURCE.removesuffix(".tar.gz") + "/"
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as src:
        files = {}
        for m in src:
            name = m.name.removeprefix(root)
            check(m.isfile() and m.name.startswith(root) and name and name not in files
                  and not name.startswith("/") and ".." not in PurePosixPath(name).parts
                  and "\\" not in name, f"Unexpected source archive entry: {m.name}")
            files[name] = m

        def read(name):
            return src.extractfile(files[name]).read()

        expected = sums(read("SHA256SUMS"))
        check(set(files) == {*expected, "SHA256SUMS"}, "Incomplete source checksum list")
        for name, digest in expected.items():
            check(sha(read(name)) == digest, f"Bad source archive checksum: {name}")
        check(read("LICENSE") == license_text and b"GNU GENERAL PUBLIC LICENSE" in license_text,
              "Mihomo license mismatch")
        check(files["build-uvpnc.sh"].mode & 0o111 and BUILD_TAG in read("build-uvpnc.sh"),
              "Missing updated build script")
        check(read("patches/ORDER.txt").decode().splitlines()[-len(PATCHES):] == list(PATCHES)
              and all("patches/" + patch in files for patch in PATCHES), "Missing Mihomo patches")
        check({"tunnel/uvpnc_trace.go", "hub/route/uvpnc_trace.go", "constant/uvpnc_flow.go"} <= files.keys(),
              "Incomplete Mihomo sources")
        check(sums(read("BINARIES.sha256")) ==
              {f"mihomo-{a}": sha(programs[a, "core"]) for a in PLATFORMS},
              "Mihomo build differs from the binaries listed in the source archive")
    return data


def inputs(folder):
    plain = {}
    for arch in PLATFORMS:
        for key, program in PROGRAMS.items():
            data = regular(folder / f"{program}-{arch}")
            check_binary("panel" if key == "panel" else "mihomo", data, arch)
            if key == "panel":
                check(VERSION.encode() in data and b"0.77b-personal1" not in data
                      and b"uvpnc-trace" in data and b"uvpnc-client-dns" in data, f"Wrong {arch} panel")
            else:
                check(b"v1.19.35" in data and BUILD_TAG in data, f"Wrong {arch} Mihomo")
            plain[arch, key] = data
    return plain


def compressed(plain, upx):
    tool = upx.resolve(strict=True)
    version = subprocess.check_output([tool, "--version"], text=True).splitlines()[0]
    check(version == "upx 5.3.1", "Expected UPX 5.3.1")

    def compress(key):
        raw = plain[key]
        body = pack(tool, raw)  # --best --lzma, -t, -d, then byte-for-byte comparison
        check(4096 <= len(body) < len(raw) and body[:7] == raw[:7] and body[18:20] == raw[18:20]
              and b"UPX!" in body[:4096], f"Wrong UPX target: {key}")
        return key, body

    # Start with the two large Go executables and limit peak memory.
    jobs = [(a, k) for k in ("core", "panel") for a in PLATFORMS]
    with ThreadPoolExecutor(max_workers=2) as pool:
        return dict(pool.map(compress, jobs))


def image(source, target, old, plain, packed, arch, suffix, revision):
    check(old["platform"] == PLATFORMS[arch] and old["version"] == BASE_VERSION + suffix, source.name)
    layout, index, manifest, config, raw = unpack(verified(source, old["sha256"]), old)
    tag = VERSION + suffix
    prefix = "packed_" if suffix else ""
    payload = packed if suffix else plain
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as root:
        notices = root.extractfile(NOTICES).read()
        alias = root.getmember("usr/local/bin/mihomo")
        check(alias.issym() and alias.linkname == "/mihomo", "Expected a single copy of Mihomo")
        check(root.getmember("mihomo").mode & 0o111, "Mihomo is not executable")
    check(notices.count(BASE_VERSION.encode()) == 2, "Expected release name and source URL")
    updates = {
        PANEL: (old[prefix + "panel_sha256"], payload[arch, "panel"]),
        "mihomo": (old[prefix + "core_sha256"], payload[arch, "core"]),
        STAMP: (sha((old["version"] + "\n").encode()), (tag + "\n").encode()),
        NOTICES: (sha(notices), notices.replace(BASE_VERSION.encode(), VERSION.encode())),
    }
    new_raw, fingerprints, sizes = layer(raw, updates)
    del raw
    config["config"]["Labels"].update({"org.opencontainers.image.version": tag,
                                       "org.opencontainers.image.revision": revision})
    config["created"] = CREATED
    history, = config["history"]
    check(history["created_by"].count(old["version"]) == 1, "Wrong OCI history")
    history.update(created=CREATED, created_by=history["created_by"].replace(old["version"], tag))
    image_id = package(target, layout, index, manifest, config, new_raw)
    del new_raw
    data = target.read_bytes()
    result = dict(version=tag, platform=PLATFORMS[arch], base_sha256=old["sha256"],
                  layer_sha256=manifest["layers"][0]["digest"].removeprefix("sha256:"),
                  image_id=image_id, panel_sha256=sha(plain[arch, "panel"]), core_sha256=sha(plain[arch, "core"]),
                  sizes=sizes, bytes=len(data), sha256=sha(data))
    if suffix:
        result.update(packed_panel_sha256=sha(packed[arch, "panel"]), packed_core_sha256=sha(packed[arch, "core"]),
                      upx="upx 5.3.1", upx_flags=FLAGS)
    *actual, output_raw = unpack(data, result)
    check(actual == [layout, index, manifest, config], "Changed OCI configuration")
    _, _, measured = layer(output_raw, updates, fingerprints)
    check(measured == sizes, "Changed image sizes")
    print(target.name, image_id, flush=True)
    return result


def prepare_panel(info, base):
    """Pin the supported source panels. A component upgrade preserves the installation image ID."""
    kit = Path(__file__).resolve().parents[2] / "version/0.8b/universal-vpn"
    hashes = sums(verified(kit / "SHA256SUMS", "b67d071a1c99929797e33c715146d7e620525eb3ebf6a4455351224c0ae9123e"))
    old = json.loads(verified(kit / "BUILD-INFO.json", hashes["BUILD-INFO.json"]))
    kit = kit.parents[1] / "0.81b/universal-vpn"
    hashes = sums(verified(kit / "SHA256SUMS", "7f25670397d8695575dd6a7ab74512cdd3bfb3eb28115f3c13dbf3a15b5b510c"))
    prior = json.loads(verified(kit / "BUILD-INFO.json", hashes["BUILD-INFO.json"]))
    kit = kit.parents[1] / "0.82b/universal-vpn"
    hashes = sums(verified(kit / "SHA256SUMS", "1162a06ee5a158c7cb23fdc3ee74c26c24d9ff2c9226e7d59846cfc315c18339"))
    last = json.loads(verified(kit / "BUILD-INFO.json", hashes["BUILD-INFO.json"]))
    lines = []
    for name, (_, suffix) in IMAGES.items():
        src, dst = old["images"][name], info["images"][name]
        prefix = "packed_" if suffix else ""
        core, panel = prefix + "core_sha256", prefix + "panel_sha256"
        prev, latest = prior["images"][name], last["images"][name]
        check(src[core] == prev[core] == latest[core] == dst[core] and dst[panel] not in (src[panel], prev[panel], latest[panel]),
              "Expected panel-only upgrade")
        space = (dst["sizes"]["panel"] + 1023) // 1024 + 8192
        args = f'{name} {dst["bytes"]} {dst["sha256"]} {dst["layer_sha256"]} {src[core]} {src[panel]} {dst[panel]} {space}'
        args += f' {prev[panel]} {latest[panel]}'
        for item in (src, prev, latest, base["images"][name]):
            lines.append(':if ($current="' + item["image_id"] + '") do={ :set params "' + args + '" }')
    script = render.swap(render.read("prepare-panel.rsc.in"), "#@MATCH_IMAGES@", "\n".join(lines))
    shell = render.read("prepare-panel.sh")
    check("'" not in shell and f"/v{VERSION}/" in shell, "Unsafe or mismatched shell command")
    program = "\n".join(':set program ($program . ' + json.dumps(line + "\n").replace("$", "\\$") + ')'
                        for line in shell.splitlines())
    return render.encode(PREPARE, render.swap(script, "#@PREPARE_PROGRAM@", program))


def build(base, panels, output, revision, changelog, upx, github=False):
    check(not output.exists() and not output.is_symlink(), f"Output already exists: {output}")
    check(re.fullmatch("[0-9a-f]{40}", revision), "Expected full git revision")
    check(render.VERSION == VERSION, "Mismatched VETH templates")
    changes = changelog.read_text(encoding="utf-8-sig")
    check(VERSION in changes, "Mismatched changelog")
    known = sums(verified(base / "SHA256SUMS", BASE_SUMS))
    info = json.loads(verified(base / "BUILD-INFO.json", known["BUILD-INFO.json"]))
    check(info["version"] == BASE_VERSION and info["images"].keys() == IMAGES.keys(), "Unexpected release")
    assets = {name: verified(base / name, known[name]) for name in ASSETS if name != SOURCE}
    plain = inputs(panels)
    assets[SOURCE] = source_archive(panels, assets["LICENSE.mihomo"], plain)
    packed = compressed(plain, upx)
    original = {"images": info["images"].copy()}
    info.update(version=VERSION, created=CREATED, source_commit=revision, mihomo_source_sha256=sha(assets[SOURCE]),
                component_abi="UVPNC-AX3-SUPERVISOR-1", component_updates=True,
                clean_install_required=False, panel_upgrade_from="0.8b",
                base_version=BASE_VERSION, core_patches=["patches/" + name for name in PATCHES])
    output.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        folder = Path(tmp) / VERSION
        folder.mkdir()
        for name, data in assets.items():
            (folder / name).write_bytes(data)
        for name, (arch, suffix) in IMAGES.items():
            item = info["images"][name]
            check(known[name] == item["sha256"], f"Inconsistent base manifest: {name}")
            info["images"][name] = image(base / name, folder / name, item, plain, packed, arch, suffix, revision)
        (folder / "BUILD-INFO.json").write_bytes((json.dumps(info, indent=2) + "\n").encode())
        (folder / "CHANGELOG.md").write_bytes(changes.encode())
        if github:
            (folder / PREPARE).write_bytes(prepare_panel(info, original))
        render.main(folder, github=github)
        check(VERSION in (folder / "README.md").read_text(encoding="utf-8").splitlines()[0], "Wrong README version")
        expected = {*IMAGES, *ASSETS, *SCRIPTS, "README.md", "CHANGELOG.md", "BUILD-INFO.json"}
        if github:
            expected.update(("install-latest.rsc", PREPARE))
        check({p.name for p in folder.iterdir()} == expected | {"SHA256SUMS"}, "Unexpected output files")
        checksums = "".join(f"{sha((folder / name).read_bytes())}  {name}\n" for name in sorted(expected))
        check((folder / "SHA256SUMS").read_bytes() == checksums.encode(), "Invalid release checksums")
        check(not output.exists() and not output.is_symlink(), f"Output already exists: {output}")
        folder.rename(output)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for name in ("base", "panels", "output", "changelog", "upx"):
        cli.add_argument("--" + name, type=Path, required=True)
    cli.add_argument("--revision", required=True, help="full source commit SHA")
    cli.add_argument("--github", action="store_true", help="include install-latest.rsc for the matching release")
    build(**vars(cli.parse_args()))
