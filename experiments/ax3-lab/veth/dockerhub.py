"""Build the standalone Docker Hub bootstrap from a verified release."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import sys

if __package__:
    from . import render
else:
    import render

HERE = Path(__file__).resolve().parent
sys.path.insert(0,str(HERE.parent))
from oci_layers import registry_row
PROJECT = HERE.parents[2]
VERSION = "0.971b"
KIT = PROJECT / "version" / VERSION / "universal-vpn"
STEPS = ("02-enable-routing.rsc", "03-disable-routing.rsc", "04-uninstall.rsc")


def repository(value):
    if not re.fullmatch(r"[a-z0-9][a-z0-9_-]{1,63}/[a-z0-9]+(?:[._-][a-z0-9]+)*", value) or len(value) > 160:
        raise ValueError("Use a Docker Hub namespace/repository without a host, tag or digest")
    return value


def split(text, boundary):
    if text.count(boundary) != 1:
        raise ValueError("Expected one installer boundary: " + boundary)
    return text.split(boundary)


def between(text, begin, end, replacement):
    before, rest = split(text, begin)
    _, after = split(rest, end)
    return before + replacement + end + after


def images(info):
    version=info["version"]
    if not render.unified_release(version):
        raise ValueError("Invalid Hub release version")
    validated = render.validate_images(info, version)
    return {f"{version}-{name.removeprefix('universal-vpn-core-').removesuffix('.tar')}": registry_row(item)
            for name, item in validated.items()}


def build(repo, kit=KIT):
    repo = repository(repo)
    info = json.loads((kit / "BUILD-INFO.json").read_text(encoding="utf-8"))
    version = info["version"]
    official = render.render(info, version)
    profiled = render.profile_render.WORKER in official
    names = (*STEPS, render.profile_render.WORKER) if profiled else STEPS
    for name in names:
        if official[name] != (kit / name).read_bytes():
            raise ValueError("Unexpected routing or removal script: " + name)
    # Share the tested architecture, disk and prompt blocks without regenerating
    # or modifying the existing TAR installer published under this tag.
    templates = render.render(info, version, base_templates=True) if profiled else official
    loader = templates["install-latest.rsc"].decode("ascii")
    setup = templates["01-install.rsc"].decode("ascii")
    header, _ = split(loader, ':if ([:len [/system script find where name="uvpn-main-veth-change"]')
    header = between(header, ":local api ", ":local arch ", "")
    header = between(header, ":local ramSlot ", ":local plain ", "")
    header = between(header, ":local ramPeaks ", ":local fullRam ", "")
    header = header.replace(':local tag "v', ':local hubRelease "v')
    header = between(header, ":local plain ", ":local ramBytes ",
                     ':local plain $model\n:local packed ($model . "-upx")\n')
    header = re.sub(r'"universal-vpn-core-([a-z0-9-]+)\.tar"', r'"\1"', header)
    header = header.replace(';"universal-vpn.install-marker";$plain;$packed', ';"universal-vpn.install-marker"')
    header = header.replace("This installer must use its matching release and scripts.",
                            "Docker Hub. Fresh installation only. No local image archive.")
    guard = render.read('hub-check.rsc')
    if render.layered(info):
        guard = guard.replace("uvpn093hub","uvpn"+render.short_version(version)+"hub")
    header += guard + "\n"
    menu_start = "# Both prompts run before the first download or write."
    menu = menu_start + split(loader, menu_start)[1].split(":local validateVeth do={")[0]
    menu = between(menu, ":local fullPeak ", ":local target ", "")
    menu = between(menu, "        :if ($pcModel) do={", '        :put ("1. Full',
                   '        :put "Docker Hub: temporary layer in RAM. The panel and data stay on disk."\n')
    menu = "\n".join(line for line in menu.splitlines() if "Previous RAM peak" not in line) + "\n"
    menu = between(menu, ":local image $plain", "# A drive may have been unplugged", "")
    menu = menu.replace("$tag", "$hubRelease")
    digest_map = {tag: item["image_id"] for tag, item in images(info).items()}
    choose = f''':local hubTag ("{version}-" . $model)
:local upx ($variant = "upx")
:if ($upx) do={{ :set hubTag ($hubTag . "-upx") }}
:local digests {render.mapping(digest_map)}
:local digest ($digests->$hubTag)
:if ([:len $digest] != 64) do={{ :error "Unknown Docker Hub image" }}
:local image ("{repo}:" . $hubTag)
:local base $target
:local lan "LAN"
:local clients "uvpn-main-lan"
:local tag "uvpn-main: base"
'''
    start = ':local root ($base . "/rootfs")'
    body = start + split(setup, start)[1]
    # The uninstaller and both routing scripts are fetched and checked before any
    # configuration changes. Their bytes are pinned to this exact public tag.
    body = between(body, "    :local uninstaller ", '\n}\n:if ([:len [/user find where name="uvpn-main-panel"]', "")
    body = render.swap(body, '    /interface veth add name=uvpn-main-veth comment=$tag address=$vCidr gateway=$vGw\n', '')
    steps = render.read('hub-fetch.rsc.in')
    root = f"https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v{version}/version/{version}/universal-vpn/"
    steps = render.swap(steps, "#@ROOT@", root)
    if profiled:
        steps = steps.replace(':local steps {', ':local steps {"05-profile.rsc";')
    steps = render.swap(steps, "#@BYTES@", render.mapping({s: len(official[s]) for s in names}))
    steps = render.swap(steps, "#@HASHES@", render.mapping({s: hashlib.sha512(official[s]).hexdigest() for s in names}))
    if render.layered(info):
        steps = render.cache_root(steps)
        steps = steps.replace("uvpn093hub","uvpn"+render.short_version(version)+"hub")
    body = between(body, '# The VETH prompt may have taken time.', "# Identify only this release's data.",
                   render.read('hub-discard.rsc') + "\n" + steps + "\n")
    body = between(body, '    /container add name=universal-vpn-core file=$image',
                   '    :if ([:len [/container find where name="universal-vpn-core"]] = 0) do={',
                   '''    /container set $instance mountlists=uvpn-main envlists=uvpn-main
} do={
    :do { $hubDiscard cid=$instance path=$root } on-error={ :put "Check the stopped container and 04-uninstall.rsc." }
''')
    body = split(body, ':put ("Image: " . $image')[0] + render.read('hub-start.rsc')
    bootstrap = header + menu + choose + body
    if profiled:
        bootstrap = render.profile_render.setup(bootstrap, official["05-profile.rsc"], hub=True)
        bootstrap = render.profile_render.registry_default(bootstrap, version, hub=True)
    for stale in ("$ramSlot", "$tarBytes", "$ramId", "$stageRam", "$fullPeak", "file=$image", "/releases/assets/"):
        if stale in bootstrap:
            raise ValueError("Unexpected archive reference " + stale)
    # Keep the whole file within RouterOS's 60 KiB file-contents limit, including
    # its embedded VETH worker. The source templates retain maintenance comments.
    # Halve indentation in the generated file only. Keep the templates readable.
    bootstrap = "\n".join(re.sub(r"^(?:  )+", lambda m: " " * (len(m[0]) // 2), line)
                          for line in bootstrap.splitlines()
                          if line.strip() and (not line.lstrip().startswith("#")
                                               or line.startswith("# Universal VPN Core.")))
    output = render.encode("install-dockerhub.rsc", bootstrap, version)
    if len(output) >= 60 * 1024:
        raise ValueError("Docker Hub bootstrap exceeds 60 KiB")
    return output


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('repository', type=repository)
    cli.add_argument('output', type=Path)
    cli.add_argument('--kit', type=Path, default=KIT)
    args = cli.parse_args()
    payload = build(args.repository, args.kit)
    args.output.parent.mkdir(exist_ok=True, parents=True)
    args.output.write_bytes(payload)
    print(args.output.name, len(payload), hashlib.sha256(payload).hexdigest())
