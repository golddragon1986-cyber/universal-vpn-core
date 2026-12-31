"""Render matching RouterOS installers from release image metadata, without network access."""

import argparse
import hashlib
import json
from pathlib import Path
import re
if __package__:
    from . import profile_render
else:
    import profile_render


HERE = Path(__file__).resolve().parent
VERSION = "0.83b"
UNIFIED = "0.91b"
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


def unified_release(release):
    # The published bundles must still render byte-for-byte, including
    # their original WAN table. Later versions publish only LAN policies.
    return isinstance(release, str) and bool(re.fullmatch(r"(?:0\.9[1-9][0-9]{0,4}|[1-9][0-9]{0,3}\.\d{1,6})(?:b|rc)",release))


def short_version(release):
    return release.removesuffix("b").replace(".","")


def install_guard(info, release):
    # Keep all published script hashes through 0.95b. Local test kits can
    # exercise the new installer with existing image metadata.
    if "routeros_guard" in info:
        if type(info["routeros_guard"]) is not bool:
            raise ValueError("routeros_guard must be a boolean")
        if info["routeros_guard"] and not unified_release(release):
            raise ValueError("RouterOS guard requires a unified installer")
        return info["routeros_guard"]
    major, minor = release.removesuffix("rc").removesuffix("b").split(".")
    return (int(major), int(minor.ljust(6, "0"))) > (0, 950000)


def guarded_activation(script, preflight):
    # Both bootstraps import 02 after starting the container. Run the same
    # checks again on manual activation, before the first routing change.
    start = ":do {\n    /ip route add dst-address=198.18.0.0/16"
    script = swap(script, start, preflight + "\n" + start.replace(":do {", ":onerror ugActivation in={"))
    # v1 rolls back its own writes on failure. Extend the outer rollback to
    # cover routing too, keeping the original failure visible on the console.
    guard = read("guard.rsc").removeprefix("{\n").removesuffix("\n}")
    rollback = "} on-error={\n    :foreach id in=[/ip firewall nat find where comment=$tag"
    script = swap(script, rollback, guard + "\n" + rollback.replace("on-error=", "do="))
    return swap(script, ':error "Activation failed; activation rules removed"',
                ':error ("Activation failed; activation rules removed: " . $ugActivation)')


def guard_removal(script, before):
    # 04 can also run after 03 or a failed activation. A missing guard is
    # normal only when none of its resources remain.
    remove = read("guard-remove.rsc")
    remove = swap(remove, ":local ugOwner ", read("guard-owner.rsc") + "\n:local ugOwner ")
    cleanup = read("guard-present.rsc") + "\n:if ($ugPresent) do=" + remove
    return swap(script, before, cleanup + "\n" + before)


def layered(info):
    flags = {"layers" in row or "registry" in row for row in info["images"].values()}
    if len(flags) != 1:
        raise ValueError("Mixed image layouts in one kit")
    return True in flags


def cache_root(script):
    return swap(script, "interface=uvpn-main-veth root-dir=$root ",
                'interface=uvpn-main-veth root-dir=$root layer-dir=($base . "/layers") ')


def allow_staging_root(script, *, absolute_only=False):
    # Side-by-side updates alternate between two slots, on internal storage
    # as well as USB. Compare the entire path under the marker's directory.
    anchor = '    :local rootPath [:tostr [/container get $instance root-dir]]'
    match = '$rootPath=("/" . $base . "/rootfs" . $suffix)'
    if not absolute_only:
        match += ' || $rootPath=($base . "/rootfs" . $suffix)'
    return swap(script, anchor, anchor + '''
    :foreach suffix in={"-usb-a";"-usb-b"} do={
        :if (''' + match + ''') do={:set root ($base . "/rootfs" . $suffix)}
    }''')


def uninstall_layers(script, *, guarded=False):
    # Earlier releases checked absolute slot paths in 04 only. Its exact bytes
    # are pinned in 01 and in the bootstraps.
    script = allow_staging_root(script, absolute_only=not guarded)
    script = swap(script, ':local instance [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]',
                  ':local previousLayers [:toarray ""]\n:local privateLayers ("/" . $base . "/layers")\n'
                  ':local instance [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]')
    script = swap(script, '    :if ($rootPath != $root && $rootPath != ("/" . $root))',
                  '''    :if ([:tostr [/container get $instance layer-dir]]=$privateLayers) do={
        :set previousLayers [/container get $instance layers]
    }
    :if ($rootPath != $root && $rootPath != ("/" . $root))''')
    return swap(script, "/file remove [find where name=$marker]",
                read("remove-layers.rsc") + "\n/file remove [find where name=$marker]")


def validate_images(info, release=VERSION, pc=False):
    if info.get("version") != release:
        raise ValueError("Mismatched version")
    images = info.get("images")
    expected_images = PC_IMAGES if pc else IMAGES
    if unified_release(release):
        expected_images = IMAGES | PC_IMAGES
    if not isinstance(images, dict) or images.keys() != expected_images.keys():
        raise ValueError("Incomplete image set")
    for name, (platform, version) in expected_images.items():
        item = images[name]
        expected = release + version[len(VERSION):]
        if (not isinstance(item, dict)
            or item.get("version", None if unified_release(release) else expected) != expected
            or item.get("platform", None if unified_release(release) else platform) != platform):
            raise ValueError("Mismatched image metadata: " + name)
        for key in ("image_id", "sha256"):
            value = item.get(key)
            if not isinstance(value, str) or not re.fullmatch("[a-f0-9]{64}", value):
                raise ValueError(f"Bad {key}: {name}")
        size = item.get("bytes")
        if type(size) is not int or size < 1:
            raise ValueError("Invalid TAR size: " + name)
        if size > (64 if name in PC_IMAGES else 32) * 1024 * 1024:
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


def unified_target(script, disk_limits):
    start = script.index(':local model "armv7"')
    end = script.index(':if ([/system device-mode', start)
    targets = swap(read("targets.rsc"), "#@DISK_LIMITS@", disk_limits)
    return script[:start] + targets + "\n" + script[end:]


def loader_downloads(loader, unified):
    # Older pinned bootstraps fetched two routing scripts via the asset API.
    # Preserve their exact bytes. In 0.91b all four steps come from raw URLs
    # with a pinned SHA-512 to avoid long HTTP redirect headers in RouterOS.
    routing = '"02-enable-routing.rsc";"03-disable-routing.rsc";'
    assets = "" if unified else routing
    steps = routing if unified else ""
    loader = swap(loader, "#@GITHUB_ASSETS@", "{" + assets + "$image}")
    loader = swap(loader, "#@RAW_STEPS@", "{" + steps + '"04-uninstall.rsc";"01-install.rsc"}')
    add = "/disk add type=tmpfs slot=$ramSlot tmpfs-max-size=48M smb-sharing=no media-sharing=no"
    if unified:
        add = (":local tarLimit 33554432\n"
               "    :if ($pcModel) do={\n"
               "        :set tarLimit 67108864\n"
               "        " + add.replace("48M", "64M") + "\n"
               "    } else={\n"
               "        " + add + "\n"
               "    }")
        loader = swap(loader, "#@LEGACY_ROUTING_STEPS@\n", "")
    else:
        check = "    $checkTarget $diskChoice ($diskIds->$diskChoice) $required $target\n    /file add"
        loader = swap(loader, check, '    :set files {' + routing[:-1] + '}\n' + check)
        loader = swap(loader, "#@LEGACY_ROUTING_STEPS@", "    " + read("legacy-routing-steps.rsc"))
    loader = swap(loader, "#@ADD_RAM@", "    " + add)
    return swap(loader, "#@MAX_TAR@", "$tarLimit" if unified else "33554432")


def render(info, release=VERSION, pc=False, *, base_templates=False):
    if release not in (VERSION, "0.9b") and not unified_release(release):
        raise ValueError("Unknown template version")
    if pc and release != "0.9b":
        raise ValueError("Unexpected PC release")
    images = validate_images(info, release, pc)
    unified = unified_release(release)
    def template(name):
        body = read(name)
        if release != VERSION:
            short = short_version(release)
            body = body.replace("0.83b", release).replace("uvpn083", "uvpn" + short).replace("uvpnRemove083", "uvpnRemove" + short)
            if name == "release-ram.rsc":
                # RouterOS can report an error after removing tmpfs. Keep the pinned 0.83b pair intact.
                body = swap(body, "/disk remove $owned\n    :return true",
                            ":do { /disk remove $owned } on-error={ :delay 1s }\n"
                            "    :delay 1s\n    :return ([:len [/disk find where slot=$slotName]] = 0)")
        return body
    # PC staging reserves are provisional, independent of the ARM measurements.
    ram = mapping({name: ((256 if "-upx" in name else 192) * 1024**2
                          if name in PC_IMAGES else ram_bytes(PEAK_KIB[name])) for name in images})
    image_ids = {name: item["image_id"] for name, item in images.items()}
    sizes = {name: item["bytes"] for name, item in images.items()}
    hashes = {name: "sha256:" + item["sha256"] for name, item in images.items()}

    # The bootstrap checks VETH before downloading. 01 rechecks the target
    # because the same address may have been taken during the download.
    validate = read("validate.rsc")
    prompt = validate + "\n" + read("prompt.rsc")
    guarded = install_guard(info, release)
    if guarded:
        preflight = read("guard-present.rsc") + "\n" + read("guard-preflight.rsc")
        prompt += "\n" + preflight
    worker = swap(read("worker.rsc.in"), "#@VALIDATOR@", validate)
    check = read("check-owned.rsc")
    rest = read("check-rest.rsc")
    removal = swap(template("04-uninstall.rsc.in"), "#@VETH_CHECK@", check)
    if layered(info):
        removal = uninstall_layers(removal, guarded=guarded)
    if guarded:
        removal = guard_removal(removal, ":if ([:len $instance] = 1) do={\n    :if ([/container get $instance running]")
    remove_bytes = encode("04-uninstall.rsc", removal, release)
    setup = swap(template("01-install.rsc.in"), "#@VETH_PROMPT@", prompt)
    historical = release in (VERSION, "0.9b", UNIFIED)
    for operation in ("setup", "cleanup"):
        prior = (HERE / f"legacy-wan-{operation}.rsc").read_text(encoding="utf-8") if historical else ""
        setup = swap(setup, f"#@LEGACY_WAN_{operation.upper()}@\n", prior)
    setup = swap(setup, "@WAN_CHECK@", ' || [:len [/routing table find where name="uvpn-main-direct"]] > 0' if historical else "")
    setup = swap(setup, "@WAN_RESOURCE@", " or WAN bypass" if historical else "")
    if unified:
        disk_limits = read("legacy-disk-091.rsc" if historical else "disk-limits.rsc")
        setup = unified_target(setup, disk_limits)
        setup = swap(setup, ":if ($upx) do={ :set minimum 51380224 }",
                     ":local minimum ($fullBytes - 1048576)\n"
                     ":if ($upx) do={ :set minimum ($upxBytes - 1048576) }")
        setup = swap(setup, "ARMv7 or ARM64 TAR", "TAR for this architecture")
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
    if layered(info):
        setup = cache_root(setup)
        setup = swap(setup, '{"rootfs";"data";"universal-vpn.install-marker"}',
                     '{"rootfs";"layers";"data";"universal-vpn.install-marker"}')
    result = {"01-install.rsc": encode("01-install.rsc", setup, release)}
    for name in ("02-enable-routing.rsc", "03-disable-routing.rsc"):
        body = swap(template(name + ".in"), "#@VETH_CHECK@", check)
        if guarded:
            if layered(info):
                body = allow_staging_root(body)
            if name == "02-enable-routing.rsc":
                body = guarded_activation(body, preflight)
            else:
                body = guard_removal(body, ":foreach id in=[/ip firewall nat find where comment=$tag and chain=dstnat")
        result[name] = encode(name, body, release)
    result["04-uninstall.rsc"] = remove_bytes
    if pc:
        return result  # Offline kit. The published v0.9b loader only has ARM assets.
    peaks = mapping({name: f"{PEAK_KIB[name] / 1024:.1f}" for name in images if name in PEAK_KIB})
    # Keep the fixed 0.83b pair pinned. Later tags ship the exact steps in version/.
    pair = ("289823970507646efc2f4381f0cff321fd561779/scripts/" if release == VERSION
            else f"v{release}/version/{release}/universal-vpn/")
    step_root = "https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/" + pair
    steps = result.copy() if unified else {name: result[name] for name in ("01-install.rsc", "04-uninstall.rsc")}
    if any(len(step) >= 60 * 1024 for step in steps.values()):
        raise ValueError("Paired script exceeds RouterOS file contents limit")
    # Hash the exact LF-terminated asset bytes. The bootstrap does not fetch itself.
    for name, payload in result.items():
        if name in steps:
            continue
        sizes[name] = len(payload)
        hashes[name] = "sha256:" + hashlib.sha256(payload).hexdigest()
    loader = template("install-latest.rsc.in")
    menu = template("install-menu.rsc")
    if unified:
        loader = unified_target(loader, disk_limits)
        if not historical:
            menu = swap(menu, "Disk minimum includes 15 MiB for subscriptions and logs.",
                        "Disk minimum is for installation. Leave extra space for subscriptions, GeoDAT and logs.")
        menu = swap(menu, '        :put "Free RAM = 0.81b peak + 20%, rounded up to 4 MiB steps."\n'
                          '        :put "In those tests Full staged the TAR on disk, UPX in RAM."',
                          '        :if ($pcModel) do={\n'
                          '            :put "Provisional x86 thresholds. The TAR is staged in RAM."\n'
                          '        } else={\n'
                          '            :put "Free RAM = 0.81b peak + 20%, rounded up to 4 MiB steps."\n'
                          '            :put "In those tests Full staged the TAR on disk, UPX in RAM."\n'
                          '        }')
        for field in ("fullPeak", "upxPeak"):
            message = ':put ("   Previous RAM peak: " . $' + field + ' . " MiB")'
            menu = swap(menu, message, ":if (!$pcModel) do={ " + message + " }")
    loader = loader_downloads(loader, unified)
    loader = swap(loader, "#@INSTALL_MENU@", menu)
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
    if not base_templates and profile_render.enabled(info, release):
        if not unified or not guarded:
            raise ValueError("The installation profile requires a current RouterOS kit")
        return profile_render.build(result, release, encode, mapping)
    return result


def file_hash(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def main(folder, github=False):
    info = json.loads((folder / "BUILD-INFO.json").read_text(encoding="utf-8"))
    release = info.get("version")
    scripts = render(info, release)
    if release == "0.97b" and profile_render.WORKER in scripts:
        scripts["upgrade-profile.rsc"] = profile_render.migration(scripts, release, mapping)
    if release == "0.971b" and profile_render.WORKER in scripts:
        scripts[profile_render.UPGRADE_097] = profile_render.archive_097(render, mapping)
    for name, item in info["images"].items():
        archive = folder / name
        if archive.stat().st_size != item["bytes"] or file_hash(archive) != item["sha256"]:
            raise ValueError("Archive size or SHA-256 mismatch: " + name)
    for name, payload in scripts.items():
        if name == "install-latest.rsc" and not github:
            continue  # Requires published release assets for this exact tag.
        print(name, len(payload))
        (folder / name).write_bytes(payload)
    if release == VERSION:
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
