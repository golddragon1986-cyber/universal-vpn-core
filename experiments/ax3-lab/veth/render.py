"""Render matching RouterOS installers from release image metadata, without network access."""

import argparse
import hashlib
import json
from pathlib import Path
import re


HERE = Path(__file__).resolve().parent
VERSION = "0.83b"
PLATFORMS = {"armv7": "linux/arm/v7", "arm64": "linux/arm64"}
IMAGES = {
    f"universal-vpn-core-{arch}{suffix}.tar": (platform, VERSION + suffix)
    for arch, platform in PLATFORMS.items()
    for suffix in ("", "-upx")
}

# Maximum drop in free RouterOS memory during the 0.81b clean install and
# first start, measured in KiB on RB4011 and hAP ax3. Full used disk for
# the TAR, UPX used tmpfs. Round only after applying the 20% margin.
PEAK_KIB = {
    "universal-vpn-core-armv7.tar": 39596,
    "universal-vpn-core-armv7-upx.tar": 83764,
    "universal-vpn-core-arm64.tar": 50108,
    "universal-vpn-core-arm64-upx.tar": 99428,
}


def ram_bytes(peak_kib):
    """ceil(peak KiB * 6/5 / 4096) in 4 MiB blocks, returned in bytes."""
    block_kib = 4 * 1024
    blocks = (peak_kib * 6 + 5 * block_kib - 1) // (5 * block_kib)
    return blocks * block_kib * 1024


def read(name):
    return (HERE / name).read_text(encoding="utf-8").strip()


def swap(script, token, value):
    if script.count(token) != 1:
        raise ValueError("Missing or repeated template token " + token)
    return script.replace(token, value)


PC_IMAGES = {
    f"universal-vpn-core-{cpu}{suffix}.tar": (f"linux/{cpu}", VERSION + suffix)
    for cpu in ("amd64", "386") for suffix in ("", "-upx")
}


def validate_images(info, release=VERSION, pc=False):
    if info.get("version") != release:
        raise ValueError("Mismatched version")
    images = info.get("images")
    expected_images = PC_IMAGES if pc else IMAGES
    if not isinstance(images, dict) or images.keys() != expected_images.keys():
        raise ValueError("Incomplete image set")
    for name, (platform, version) in expected_images.items():
        item = images[name]
        expected = release + version[len(VERSION):]
        if item.get("version", expected) != expected or item.get("platform", platform) != platform:
            raise ValueError("Mismatched image metadata: " + name)
        for key in ("image_id", "sha256"):
            value = item.get(key)
            if not isinstance(value, str) or not re.fullmatch("[a-f0-9]{64}", value):
                raise ValueError(f"Bad {key}: {name}")
        size = item.get("bytes")
        if type(size) is not int or size < 1:
            raise ValueError("Invalid TAR size: " + name)
        if size > (64 if pc else 32) * 1024 * 1024:
            raise ValueError("RAM staging budget exceeded: " + name)
    return images


def mapping(values):
    # Names are fixed by the renderer. Values are validated digests or byte counts.
    pairs = (f'"{key}"={json.dumps(values[key])}' for key in sorted(values))
    return "{" + ";".join(pairs) + "}"


def encode(name, script, release=VERSION):
    payload = (script + "\n").encode("ascii")
    if "#@" in script or len(payload) >= 65535 or release not in script:
        raise ValueError("Invalid generated script: " + name)
    return payload


def render(info, release=VERSION, pc=False):
    if release not in (VERSION, "0.9b"):
        raise ValueError("Unknown template version")
    if pc and release != "0.9b":
        raise ValueError("Unexpected PC release")
    images = validate_images(info, release, pc)
    def template(name):
        body = read(name)
        if release == "0.9b":
            body = body.replace("0.83b",release).replace("uvpn083","uvpn09").replace("uvpnRemove083","uvpnRemove09")
            if name == "release-ram.rsc":
                # RouterOS can report an error after removing tmpfs. Keep the pinned 0.83b pair intact.
                body = swap(body, "/disk remove $owned\n    :return true",
                            ":do { /disk remove $owned } on-error={ :delay 1s }\n"
                            "    :delay 1s\n    :return ([:len [/disk find where slot=$slotName]] = 0)")
        return body
    # PC staging reserves are provisional, independent of the ARM measurements.
    ram = mapping({name: ((256 if "-upx" in name else 192) * 1024**2
                          if pc else ram_bytes(PEAK_KIB[name])) for name in images})
    image_ids = {name: item["image_id"] for name, item in images.items()}
    sizes = {name: item["bytes"] for name, item in images.items()}
    hashes = {name: "sha256:" + item["sha256"] for name, item in images.items()}

    # The bootstrap checks VETH before downloading. 01 rechecks the target
    # because the same address may have been taken during the download.
    validate = read("validate.rsc")
    prompt = validate + "\n" + read("prompt.rsc")
    worker = swap(read("worker.rsc.in"), "#@VALIDATOR@", validate)
    check = read("check-owned.rsc")
    rest = read("check-rest.rsc")
    removal = swap(template("04-uninstall.rsc.in"), "#@VETH_CHECK@", check)
    remove_bytes = encode("04-uninstall.rsc", removal, release)
    setup = swap(template("01-install.rsc.in"), "#@VETH_PROMPT@", prompt)
    if pc:
        start = setup.index(':local model "armv7"')
        end = setup.index(':if ([/system device-mode', start)
        setup = setup[:start] + """:local model "386"
:local minimum 134217728
:if (($arch="x86_64") || ($arch="amd64") || ($arch="x86-64")) do={
    :set model "amd64"
} else={
    :if (($arch!="x86") && ($arch!="i386") && ($arch!="i686")) do={ :error "RouterOS x86 or x86_64 required" }
}
""" + setup[end:]
        setup = swap(setup, ":set minimum 51380224", ":set minimum 67108864")
        setup = swap(setup, "ARMv7 or ARM64 TAR", "386 or amd64 TAR")
    setup = swap(setup, "#@REST_CHECK@", rest)
    setup = swap(setup, "#@REMOVE_HASH@", hashlib.sha512(remove_bytes).hexdigest())
    setup = swap(setup, "#@VETH_WORKER@", worker)
    setup = swap(setup, "#@IMAGE_IDS@", mapping(image_ids))
    setup = swap(setup, "#@TAR_BYTES@", mapping(sizes))
    setup = swap(setup, "#@RAM_BYTES@", ram)
    setup = swap(setup, "#@RELEASE_RAM@", template("release-ram.rsc"))
    result = {"01-install.rsc": encode("01-install.rsc", setup, release)}
    for name in ("02-enable-routing.rsc", "03-disable-routing.rsc"):
        result[name] = encode(name, swap(template(name + ".in"), "#@VETH_CHECK@", check), release)
    result["04-uninstall.rsc"] = remove_bytes
    if pc:
        return result  # Offline kit. The published v0.9b loader only has ARM assets.
    peaks = mapping({name: f"{PEAK_KIB[name] / 1024:.1f}" for name in images})
    # Keep the fixed 0.83b pair pinned. Later tags ship the exact steps in version/.
    pair = ("289823970507646efc2f4381f0cff321fd561779/scripts/" if release == VERSION
            else f"v{release}/version/{release}/universal-vpn/")
    step_root = "https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/" + pair
    steps = {name: result[name] for name in ("01-install.rsc", "04-uninstall.rsc")}
    if any(len(step) >= 60 * 1024 for step in steps.values()):
        raise ValueError("Paired script exceeds RouterOS file contents limit")
    # Hash the exact LF-terminated asset bytes. The bootstrap does not fetch itself.
    for name, payload in result.items():
        if name in steps:
            continue
        sizes[name] = len(payload)
        hashes[name] = "sha256:" + hashlib.sha256(payload).hexdigest()
    loader = swap(template("install-latest.rsc.in"), "#@INSTALL_MENU@", template("install-menu.rsc"))
    loader = swap(loader, "#@RAM_BYTES@", ram)
    loader = swap(loader, "#@RAM_PEAKS@", peaks)
    loader = swap(loader, "#@VETH_PROMPT@", prompt)
    loader = swap(loader, "#@RELEASE_RAM@", template("release-ram.rsc"))
    loader = swap(loader, "#@REST_CHECK@", rest)
    loader = swap(loader, "#@STEP_ROOT@", step_root)
    loader = swap(loader, "#@STEP_BYTES@", mapping({k:len(b) for k,b in steps.items()}))
    loader = swap(loader, "#@STEP_HASHES@", mapping({k:hashlib.sha512(b).hexdigest() for k,b in steps.items()}))
    loader = swap(loader, "#@ASSET_HASHES@", mapping(hashes))
    loader = swap(loader, "#@ASSET_BYTES@", mapping(sizes))
    if f':local tag "v{release}"' not in loader:
        raise ValueError("Mismatched release tag")
    result["install-latest.rsc"] = encode("install-latest.rsc", loader, release)
    return result


def file_hash(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def main(folder, github=False):
    info = json.loads((folder / "BUILD-INFO.json").read_text(encoding="utf-8"))
    scripts = render(info)
    for name, item in info["images"].items():
        archive = folder / name
        if archive.stat().st_size != item["bytes"] or file_hash(archive) != item["sha256"]:
            raise ValueError("Archive size or SHA-256 mismatch: " + name)
    for name, payload in scripts.items():
        if name == "install-latest.rsc" and not github:
            continue  # Requires published release assets for this exact tag.
        print(name, len(payload))
        (folder / name).write_bytes(payload)
    (folder / "README.md").write_bytes((read("README.md") + "\n").encode("utf-8"))
    checksums = "".join(
        f"{file_hash(path)}  {path.name}\n" for path in sorted(folder.iterdir(), key=lambda p: p.name)
        if path.is_file() and path.name != "SHA256SUMS"
    )
    (folder / "SHA256SUMS").write_bytes(checksums.encode("utf-8"))


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("images", type=Path)
    cli.add_argument("--github", action="store_true", help="Include the matching GitHub bootstrap")
    args = cli.parse_args()
    main(args.images, args.github)
