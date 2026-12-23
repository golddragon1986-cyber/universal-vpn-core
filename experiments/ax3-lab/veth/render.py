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


def read(name):
    return (HERE / name).read_text(encoding="utf-8").strip()


def swap(script, token, value):
    if script.count(token) != 1:
        raise ValueError("Missing or repeated template token " + token)
    return script.replace(token, value)


def validate_images(info):
    if info.get("version") != VERSION:
        raise ValueError("Mismatched version")
    images = info.get("images")
    if not isinstance(images, dict) or images.keys() != IMAGES.keys():
        raise ValueError("Incomplete image set")
    for name, (platform, version) in IMAGES.items():
        item = images[name]
        if item.get("version", version) != version or item.get("platform", platform) != platform:
            raise ValueError("Mismatched image metadata: " + name)
        for key in ("image_id", "sha256"):
            value = item.get(key)
            if not isinstance(value, str) or not re.fullmatch("[a-f0-9]{64}", value):
                raise ValueError(f"Bad {key}: {name}")
        size = item.get("bytes")
        if type(size) is not int or size < 1:
            raise ValueError("Invalid TAR size: " + name)
        if size > 32 * 1024 * 1024:
            raise ValueError("RAM staging budget exceeded: " + name)
    return images


def mapping(values):
    # Names are fixed by the renderer. Values are validated digests or byte counts.
    pairs = (f'"{key}"={json.dumps(values[key])}' for key in sorted(values))
    return "{" + ";".join(pairs) + "}"


def encode(name, script):
    payload = (script + "\n").encode("ascii")
    if "#@" in script or len(payload) >= 65535 or VERSION not in script:
        raise ValueError("Invalid generated script: " + name)
    return payload


def render(info):
    images = validate_images(info)
    image_ids = {name: item["image_id"] for name, item in images.items()}
    sizes = {name: item["bytes"] for name, item in images.items()}
    hashes = {name: "sha256:" + item["sha256"] for name, item in images.items()}

    # The bootstrap checks VETH before downloading. 01 rechecks the target
    # because the same address may have been taken during the download.
    validate = read("validate.rsc")
    prompt = validate + "\n" + read("prompt.rsc")
    worker = swap(read("worker.rsc.in"), "#@VALIDATOR@", validate)
    setup = swap(read("01-install.rsc.in"), "#@VETH_PROMPT@", prompt)
    setup = swap(setup, "#@VETH_WORKER@", worker)
    setup = swap(setup, "#@IMAGE_IDS@", mapping(image_ids))
    setup = swap(setup, "#@TAR_BYTES@", mapping(sizes))
    setup = swap(setup, "#@RELEASE_RAM@", read("release-ram.rsc"))
    result = {"01-install.rsc": encode("01-install.rsc", setup)}
    check = read("check-owned.rsc")
    for name in ("02-enable-routing.rsc", "03-disable-routing.rsc", "04-uninstall.rsc"):
        result[name] = encode(name, swap(read(name + ".in"), "#@VETH_CHECK@", check))

    # 01 uses both TARs from RAM. Do not mix it with the older release step.
    setup_url = ("https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/"
                 "0ea5a7a8db9137c10063ccb03d50b1a79d93d3f1/scripts/01-install.rsc")
    step = result["01-install.rsc"]
    if len(step) >= 60 * 1024:
        raise ValueError("01-install.rsc exceeds RouterOS file contents limit")
    # Hash the exact LF-terminated asset bytes. The bootstrap does not fetch itself.
    for name, payload in result.items():
        if name == "01-install.rsc":
            continue
        sizes[name] = len(payload)
        hashes[name] = "sha256:" + hashlib.sha256(payload).hexdigest()
    loader = swap(read("install-latest.rsc.in"), "#@INSTALL_MENU@", read("install-menu.rsc"))
    loader = swap(loader, "#@VETH_PROMPT@", prompt)
    loader = swap(loader, "#@RELEASE_RAM@", read("release-ram.rsc"))
    loader = swap(loader, "#@SETUP_URL@", setup_url)
    loader = swap(loader, "#@SETUP_BYTES@", str(len(step)))
    loader = swap(loader, "#@SETUP_SHA512@", hashlib.sha512(step).hexdigest())
    loader = swap(loader, "#@ASSET_HASHES@", mapping(hashes))
    loader = swap(loader, "#@ASSET_BYTES@", mapping(sizes))
    if f':local tag "v{VERSION}"' not in loader:
        raise ValueError("Mismatched release tag")
    result["install-latest.rsc"] = encode("install-latest.rsc", loader)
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
