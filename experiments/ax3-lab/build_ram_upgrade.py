"""Render a self-contained terminal bridge for pre-RAM UvpnC images."""
import argparse
import json
from pathlib import Path
import re
from update_contract import CONTRACT, check_image, manifest as published, parse_manifest, version_key
from oci_layers import registry_row

HERE = Path(__file__).resolve().parent
VERSION = "0.93b"
OLD = tuple(v for v in CONTRACT["historical"] if v != VERSION)
TEMPLATE = HERE / "rust/src/router/image_ram.rsc"
KIT_ROOT = None


def manifest(version):
    version_key(version)
    if KIT_ROOT and version not in CONTRACT["historical"]:
        return parse_manifest((KIT_ROOT / ("release-"+version) / "BUILD-INFO.json").read_bytes(),version)
    return published(version)


def template(variant):
    worker = TEMPLATE.with_name("image_worker.rsc").read_text(encoding="ascii")
    if variant.name != "image_usb.rsc":
        worker = worker.replace("@TRANSITION@", TEMPLATE.with_name("image_switch.rsc").read_text(encoding="ascii"))
    for section in variant.read_text(encoding="ascii").split("#%")[1:]:
        name, _, body = section.partition("\n")
        key = f"@{name}@"
        assert worker.count(key) == 1
        worker = worker.replace(key, body.rstrip())
    # The standalone old panels lack the native registry probe command.
    return worker.replace("@USB_DISK@", TEMPLATE.with_name("image_usb_disk.rsc").read_text(encoding="ascii")).replace("@DIRECT_CHECK@", "").replace("@CHECK_REUSE@", "")


def release(version):
    return manifest(version)["images"]


def launch(variant):
    return {"armv7-upx":100,"arm64-upx":120,"386-upx":256,"amd64-upx":256}.get(variant,0)


def rows(usb=False, target=VERSION, sources=OLD, archive=False):
    doc = manifest(target)
    current = doc["images"]
    results = []
    for source in sources:
        if version_key(source) < version_key(doc.get("min_image_version", "0.9b")):
            raise ValueError("Requires data migration")
        if version_key(source) == version_key(target):
            raise ValueError("Choose a different version")
        if version_key(source) > version_key(target):
            if not usb or not doc.get("update", CONTRACT["template"])["allow_downgrade"]:
                raise ValueError("Terminal downgrade needs a compatible release and --usb or --internal")
        previous = release(source)
        variants = ["arm64", "arm64-upx", "armv7", "armv7-upx"]
        if usb:
            variants.extend(["386","386-upx","amd64","amd64-upx"])
        for variant in variants:
            key = "universal-vpn-core-" + variant + ".tar"
            if key not in previous or key not in current:
                continue
            old, new = previous[key], current[key]
            check_image(source, variant, old)
            check_image(target, variant, new)
            if not archive:
                new=registry_row(new)
            if old["image_id"] == new["image_id"]:
                raise ValueError("Identical image IDs")
            cpu = variant.removesuffix("-upx").replace("armv7","arm")
            need = (launch(variant)+40 if variant.endswith("-upx") else 160) * 1048576
            if usb:
                need = new["bytes"] + new["sizes"]["blocks_4k"] + 16 * 1048576
            asset = ""
            if archive:
                if not re.fullmatch("[0-9a-f]{64}", new["sha256"]):
                    raise ValueError("Invalid archive hash")
                asset = (f'    :set uxTarSize {new["bytes"]}\n'
                         f'    :set uxTarHash "sha256:{new["sha256"]}"\n'
                         f'    :set uxTarName "{key}"\n')
            match=f'$uxOld="{old["image_id"]}"'
            if "registry" in old:
                match=f'({match} || $uxOld="{registry_row(old)["image_id"]}")'
            results.append(f':if ({match} && $uxArch="{cpu}") do={{\n'
                           f'    :set uxNew "{new["image_id"]}"\n'
                           f'    :set uxImage "golddragon86/universal-vpn-core:{target}-{variant}"\n'
                           f'    :set uxPayload {new["sizes"]["files"]}\n'
                           f'    :set uxTargetBlocks {new["sizes"]["blocks_4k"]}\n'
                           f'{asset}'
                           f'    :set uxNeed {need}\n'
                           f'    :set uxLaunch {launch(variant)*1048576}\n'
                           f'    :set uxFrom "{source}"\n}}')
    if not results:
        raise ValueError("No matching platforms")
    return "\n".join(results)


def menu_rows(versions):
    """One bounded lookup table, one disk worker. Never interpolate a user tag into a URL."""
    data = {v: manifest(v) for v in sorted(versions, key=version_key, reverse=True)}
    if len({version_key(v) for v in data}) != len(versions):
        raise ValueError("Duplicate versions")
    known, options = [], []
    seen = set()
    for rev, doc in data.items():
        sources = [s for s in data if s != rev
                   and version_key(s) >= version_key(doc.get("min_image_version", "0.9b"))
                   and (version_key(s) < version_key(rev) or doc.get("update", CONTRACT["template"])["allow_downgrade"])]
        valid = " || ".join(f'$uxFrom="{s}"' for s in sources)
        for variant in ("arm64", "armv7", "amd64", "386"):
            for suffix in ("", "-upx"):
                name = variant + suffix
                key = f"universal-vpn-core-{name}.tar"
                if key not in doc["images"]:
                    continue
                image = doc["images"][key]
                check_image(rev, name, image)
                ident = image["image_id"]
                if ident in seen or not re.fullmatch("[0-9a-f]{64}", image["sha256"]):
                    raise ValueError("Invalid image table")
                seen.add(ident)
                arch = variant.replace("armv7", "arm")
                match=f'$uxOld="{ident}"'
                if "registry" in image:
                    other=registry_row(image)["image_id"]
                    if other in seen:
                        raise ValueError("Duplicate registry identity")
                    seen.add(other)
                    match=f'({match} || $uxOld="{other}")'
                known.append(f':if ({match} && $uxArch="{arch}") do={{:set uxFrom "{rev}"; :set uxVariant "{name}"}}')
                if not sources:
                    continue
                options.append(f''':if ($uxVariant="{name}" && ({valid})) do={{
    :put "  {rev}"
    :if ($uxWant="{rev}") do={{
        :set uxTarget "{rev}"
        :set uxNew "{ident}"
        :set uxPayload {image["sizes"]["files"]}
        :set uxTargetBlocks {image["sizes"]["blocks_4k"]}
        :set uxTarHash "sha256:{image["sha256"]}"
        :set uxTarSize {image["bytes"]}
        :set uxLaunch {launch(name)*1048576}
    }}
}}''')
    return "\n".join([':local uxVariant ""', ':local uxTarget ""', *known,
        ':if ([:len $uxFrom]=0) do={:error "Unknown UvpnC image ID or architecture"}',
        ':put ("Installed image " . $uxFrom . " " . $uxVariant . " | available releases")', *options,
        ':if ([:len $uxTarget]=0) do={:error "List only. Set uvpnMenuTarget to one of the releases above and import again."}',
        ':set uxImage ("golddragon86/universal-vpn-core:" . $uxTarget . "-" . $uxVariant)',
        ':set uxTarName ("universal-vpn-core-" . $uxVariant . ".tar")',
        ':set uxNeed ($uxTarSize + $uxTargetBlocks + 16777216)',
        ':local uxToken ($uxFrom . "-to-" . $uxTarget)',
        ':local uxAllowed ($uxConsent=$uxToken)',
        ':put ("Selected " . $uxToken . " | GitHub Releases | 96 MiB free RAM required")'])


def render(stream=None, usb=False, *, target=VERSION, source=None, internal=False, archive=False, menu=None):
    if menu:
        if source or target != VERSION or internal or stream or usb:
            raise ValueError("The menu selects its own disk and versions")
        archive = usb = True
    if internal and usb:
        raise ValueError("Select one disk")
    usb = usb or internal
    archive = archive or target in CONTRACT["github_only"]
    if archive and not usb:
        raise ValueError("GitHub release archives require --usb or --internal")
    if stream is not None:
        source=source or stream.get("source_build","0.91b")
        if version_key(source)>=version_key(target):
            raise ValueError("Stream kits are forward-only")
    sources = (source,) if source else tuple(v for v in CONTRACT["historical"] if v != target)
    if usb and stream is not None:
        raise ValueError("Select one update method")
    variant = "image_usb.rsc" if usb else ("image_stream.rsc" if stream else "image_ram.rsc")
    worker = template(TEMPLATE.with_name(variant))
    worker = worker.replace("@USE_REGISTRY@", "false" if archive else "true")
    asset_vars = ""
    if usb:
        setup = ":if ($uxInternal) do={:set uxStartMin 100663296; :set uxTmpSize 67108864}"
        load = TEMPLATE.with_name("image_registry.rsc").read_text(encoding="ascii")
        if archive:
            asset_vars = ':local uxTarName ""\n:local uxTarHash ""\n:local uxTarSize 0\n'
            setup = ":set uxStartMin 100663296\n:set uxTmpSize 67108864"
            resolve = ''':local uxMeta [:deserialize ([/tool fetch url=($uxApi . "/tags/v@TARGET@") output=user as-value check-certificate=yes]->"data") from=json options=json.no-string-conversion]
    :if (($uxMeta->"tag_name")!="v@TARGET@" || ($uxMeta->"draft")!=false || ($uxMeta->"prerelease")!=false) do={:error "unexpected release"}
    :foreach uxRow in=($uxMeta->"assets") do={
        :if (($uxRow->"name")=$uxTarName) do={
            :if ($uxAsset!=0 || ($uxRow->"digest")!=$uxTarHash || ($uxRow->"size")!=$uxTarSize || ($uxRow->"state")!="uploaded" || [:typeof ($uxRow->"id")]!="num") do={:error "unexpected archive"}
            :set uxAsset ($uxRow->"id")
        }
    }'''
            if menu:
                resolve = resolve.replace('"/tags/v@TARGET@"','"/tags/v" . $uxTarget').replace('"v@TARGET@"','("v" . $uxTarget)')
                resolve = resolve.replace('($uxMeta->"prerelease")!=false',
                    '(($uxMeta->"prerelease")!=false && !(($uxMeta->"prerelease")=true && [:pick $uxTarget ([:len $uxTarget]-2) [:len $uxTarget]]="rc"))')
            elif target.endswith("rc"):
                resolve = resolve.replace('($uxMeta->"prerelease")!=false',
                    '[:typeof ($uxMeta->"prerelease")]!="bool"')
            load = TEMPLATE.with_name("image_github.rsc").read_text(encoding="ascii").replace(
                "@RESOLVE_ASSET@", resolve.replace("@TARGET@", target))
        clean = ' && [/file get $f name]!="uvpn-upgrade/target.tar"' if archive else ""
        worker = worker.replace("@DISK_SETUP@",setup).replace("@DISK_LOAD@",load).replace("@CLEAN_ARCHIVE@",clean)
    # Use the same health endpoint on both sides of the terminal transition.
    table = menu_rows(menu) if menu else rows(usb, target, sources, archive)
    header = '''{
:local uxJob [:rndstr length=32 from="0123456789abcdef"]
:local uxOriginalSet [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $uxOriginalSet]!=1) do={:error "Expected a running UvpnC installation"}
:local uxOld [/container get $uxOriginalSet image-id]
:local uxArch [/system resource get architecture-name]
:if ($uxArch="x86" || $uxArch="i386" || $uxArch="i686") do={:set uxArch "386"}
:if ($uxArch="x86_64" || $uxArch="x86-64") do={:set uxArch "amd64"}
:local uxNew ""
:local uxFrom ""
:local uxImage ""
:local uxNeed 0
:local uxLaunch 0
:local uxPayload 0
:local uxTargetBlocks 0
:local uxPinned false
''' + asset_vars + table + '''
:if ([:len $uxNew]!=64) do={:error "Unsupported image ID or architecture"}
''' + TEMPLATE.with_name("image_health_preflight.rsc").read_text(encoding="ascii").rstrip() + '''
:set uxFrom ($uxStatus->"version")
'''
    if stream is None:
        worker = header + worker[worker.index(':local uxRoot '):].replace("@USB_LOCATION@", "")
        if internal:
            worker = worker.replace(':local uxLocation ""', ':local uxLocation ("internal|" . $uxRoot)')
        if menu:
            worker = worker.replace(':local uxLocation ""', ''':local uxLocation ""
:if ([:pick $uxRoot 0 15]="/universal-vpn/" || [:pick $uxRoot 0 7]="/flash/") do={:set uxLocation ("internal|" . $uxRoot)}''')
    else:
        variant=stream.get("platform","armv7")
        cpu=variant.removesuffix("-upx")
        if cpu not in ("armv7","arm64","386","amd64"):
            raise ValueError("Unsupported stream platform")
        name = f"universal-vpn-core-{variant}.tar"
        prev, nxt = (release(v)[name] for v in (source, target))
        nxt=registry_row(nxt)
        old_layer = prev["layers"][0]["sha256"] if "layers" in prev else prev["layer_sha256"]
        check_image(source,variant,prev)
        check_image(target,variant,nxt)
        if not (stream["source"] == prev["image_id"] and stream["target"] == nxt["image_id"]
                and stream["old_layer"] == old_layer and stream["build"] == target
                and all(re.fullmatch("[0-9a-f]{64}", stream[k]) for k in ("seed","helper"))):
            raise ValueError("Stream source, target or helper ID does not match the selected releases")
        for key, value in dict(OLD=prev["image_id"], NEW=nxt["image_id"],
                               IMAGE=f"golddragon86/universal-vpn-core:{target}-{variant}",
                               ARCH=cpu, PLATFORM=variant,
                               ENTRY="pc-ingress.sh" if cpu in ("386","amd64") else "native-entrypoint.sh",
                               NEED=max(80,launch(variant)+40)*1048576, LAUNCH=launch(variant)*1048576, PAYLOAD=nxt["sizes"]["files"],
                               BLOCKS=nxt["sizes"]["blocks_4k"], SOURCE_BLOCKS=prev["sizes"]["blocks_4k"],
                               SEED=stream["seed"], HELPER=stream["helper"], BUILD=target,
                               OLD_LAYER=old_layer, STAGED="true", PINNED="false").items():
            worker = worker.replace(f"@{key}@",str(value))
        worker = worker.replace('"@JOB@"','[:rndstr length=32 from="0123456789abcdef"]')
        worker = worker.replace(':local uxRoot ""',f':local uxFrom "{source}"\n'+
                                header[header.index(':if (![/system device-mode get fetch]'):] + ':local uxRoot ""')
    verify = TEMPLATE.with_name("image_health.rsc").read_text(encoding="ascii").rstrip() + "\n"
    worker = worker[:worker.index(':local uxReady do=')] + verify + worker[worker.index(':local uxRestoreConfig do='):]
    worker = worker.replace("@LEGACY_PREFLIGHT@", "")
    expected = "$uxSeed" if stream else "$uxNew"
    health_version = "$uxTarget" if menu else f'"{target}"'
    worker = worker.replace("@TRIAL_READY@", f'$uxHealth item=$uxCurrent url=$uxUrl version={health_version} digest={expected}')
    recovery = "$uxOld" if usb else "([:pick $uxPrefix 163 227])"
    for item in ("$uxOriginal", "$uxCurrent"):
        worker = worker.replace(f'$uxReady item={item} receipt=$uxReceipt expected=($uxPrefix . "restoring")',
                                f'$uxHealth item={item} url=$uxUrl version=$uxFrom digest={recovery}')
    # image_ram.rsc budgets growth from the verified snapshot for both the
    # terminal and panel. The historical TAR size may no longer be accurate.
    # A one-shot operator confirmation is consumed before any asynchronous work.
    preflight, transition = worker.split(':onerror uxWhy in={')
    prompt = ''':put ("UvpnC " . $uxFrom . " -> " . $uxImage . " | RAM after stop: " . ($uxNeed / 1048576) . " MiB")
:put "Keep power on and do not reboot for at least 5 minutes AND until completion. Loss of RAM backup can require reinstallation."
:if ($uxLaunch>0) do={:put ("Free RAM required for UPX startup: " . ($uxLaunch / 1048576) . " MiB")}
:foreach uxHost in={"registry-1.docker.io";"auth.docker.io";"production.cloudfront.docker.com"} do={
    :local resolved [:resolve domain-name=$uxHost type=ipv4]
    :if ($resolved in 198.18.0.0/16 && [:len [/ip route find where dst-address="198.18.0.0/16" and comment="uvpn-main: routing" and disabled=no]]>0) do={
        :local hostRoute ([:tostr $resolved] . "/32")
        :if ([:len [/ip route find where dst-address=$hostRoute and active=yes and routing-table="main"]]=0) do={ :error ("Registry DNS depends on this VPN. Check upstream DNS for " . $uxHost) }
    }
}
:if (!$uxAllowed) do={:error "Check only. Back up your data, finish pending jobs and drafts, keep power on. Set uvpnRamConfirm to UPDATE-0.93b for this operation."}
'''
    if archive:
        prompt = prompt[:prompt.index(":foreach uxHost")] + prompt[prompt.index(":if (!$uxAllowed)"):]
    if usb:
        prompt = prompt.replace('RAM after stop: ', 'USB space required: ').replace('($uxNeed / 1048576)', '(($uxNeed + 1048575) / 1048576)')
    if menu:
        prompt = prompt.replace("USB space required:", "Disk space required:").replace(
            'Set uvpnRamConfirm to UPDATE-0.93b for this operation."', 'Set uvpnMenuConfirm to the selected token and repeat with the same uvpnMenuTarget."')
        confirmation = '''
:global uvpnMenuTarget
:global uvpnMenuConfirm
:local uxWant [:tostr $uvpnMenuTarget]
:local uxConsent [:tostr $uvpnMenuConfirm]
:set uvpnMenuTarget
:set uvpnMenuConfirm
'''
    else:
        confirmation = '''
:global uvpnRamConfirm
:local uxAllowed ($uvpnRamConfirm="UPDATE-0.93b")
:set uvpnRamConfirm
'''
    preflight = preflight.replace(':local uxJob', confirmation + ':local uxJob',1)
    # Execute in the caller's session. Launch the import with :execute from
    # RouterOS for an independent job, as documented alongside this file.
    text = preflight + prompt + ':onerror uxWhy in={' + transition
    if usb:
        text = text.replace("uvpnRamConfirm", "uvpnInternalConfirm" if internal else "uvpnUsbConfirm")
        if internal:
            text = text.replace("USB space required:", "Internal disk space required:")
    token = "DOWNGRADE" if any(version_key(v) > version_key(target) for v in sources) else "UPDATE"
    text = text.replace("UPDATE-0.93b", f"{token}-{target}")
    if '@' in text or 'expected=(' in text or len(text) >= 60000:
        raise ValueError("Incomplete or oversized worker. Narrow the version list.")
    return re.sub(r"(?m)^[ \t]+$", "", text)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('output', type=Path)
    method=cli.add_mutually_exclusive_group()
    method.add_argument('--stream',type=Path,help="Matching stream helper ids.json")
    method.add_argument('--usb',action='store_true',help="Keep the running installation on USB during download")
    method.add_argument('--internal', action='store_true', help="Stage on the internal disk")
    method.add_argument('--menu', nargs='*', help="One disk script for the specified or all historical versions")
    cli.add_argument('--target', default=VERSION, help="Target version in the local release archive")
    cli.add_argument('--kit-root',type=Path,help="Directory of local release-<version> kits before publication")
    cli.add_argument('--source', help="Pin the source release, preserving architecture and variant")
    cli.add_argument('--github', action='store_true', help="Use a GitHub release TAR instead of Docker Hub")
    args=cli.parse_args()
    KIT_ROOT=args.kit_root
    target=args.output
    target.parent.mkdir(parents=True,exist_ok=True)
    script = render(json.loads(args.stream.read_bytes()) if args.stream else None, args.usb,
                    target=args.target, source=args.source, internal=args.internal, archive=args.github,
                    menu=(args.menu or tuple(CONTRACT["historical"])) if args.menu is not None else None)
    target.write_bytes(script.encode("ascii"))
