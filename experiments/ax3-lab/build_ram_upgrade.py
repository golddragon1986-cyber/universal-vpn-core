"""Render a self-contained terminal bridge for pre-RAM UvpnC images."""
import argparse
import json
from pathlib import Path
import re

HERE = Path(__file__).resolve().parent
VERSION = "0.93b"
OLD = ("0.9b", "0.91b", "0.92b")
TEMPLATE = HERE / "rust/src/router/image_ram.rsc"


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
    return worker.replace("@USB_DISK@", TEMPLATE.with_name("image_usb_disk.rsc").read_text(encoding="ascii")).replace("@DIRECT_CHECK@", "")


def release(version):
    path = HERE.parents[1] / "version" / version / "universal-vpn/BUILD-INFO.json"
    d = json.loads(path.read_text(encoding="utf-8-sig"))
    assert d["version"] == version
    return d["images"]


def launch(variant):
    return {"armv7-upx":100,"arm64-upx":120,"386-upx":256,"amd64-upx":256}.get(variant,0)


def rows(usb=False):
    current = release(VERSION)
    results = []
    for source in OLD:
        previous = release(source)
        variants = ["arm64", "arm64-upx", "armv7", "armv7-upx"]
        if usb:
            variants.extend(["386","386-upx","amd64","amd64-upx"])
        for variant in variants:
            key = "universal-vpn-core-" + variant + ".tar"
            if key not in previous and usb and source == "0.9b" and variant.startswith(("386","amd64")):
                continue
            old, new = previous[key], current[key]
            assert new["platform"] == old["platform"]
            assert new["sizes"]["files"] > 0
            growth = max(0, new["sizes"]["blocks_4k"] - old["sizes"]["blocks_4k"])
            if not usb and growth > 256 * 1024:
                raise ValueError("Unexpected permanent growth for " + variant)
            assert all(re.fullmatch("[0-9a-f]{64}", x["image_id"]) for x in (old, new))
            cpu = variant.removesuffix("-upx").replace("armv7","arm")
            need = (launch(variant)+40 if variant.endswith("-upx") else 160) * 1048576
            if usb:
                need = new["bytes"] + new["sizes"]["blocks_4k"] + 16 * 1048576
            results.append(f':if ($uxOld="{old["image_id"]}" && $uxArch="{cpu}") do={{\n'
                           f'    :set uxNew "{new["image_id"]}"\n'
                           f'    :set uxImage "golddragon86/universal-vpn-core:{VERSION}-{variant}"\n'
                           f'    :set uxPayload {new["sizes"]["files"]}\n'
                           f'    :set uxTargetBlocks {new["sizes"]["blocks_4k"]}\n'
                           f'    :set uxGrowth {growth}\n'
                           f'    :set uxNeed {need}\n'
                           f'    :set uxLaunch {launch(variant)*1048576}\n'
                           f'    :set uxFrom "{source}"\n}}')
    return "\n".join(results)


def render(stream=None, usb=False):
    if usb and stream is not None:
        raise ValueError("Select one update method")
    variant = "image_usb.rsc" if usb else ("image_stream.rsc" if stream else "image_ram.rsc")
    worker = template(TEMPLATE.with_name(variant))
    # Existing public releases do not yet acknowledge jobs via REST. In the
    # terminal variant only, verify three replies from their existing API.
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
:local uxGrowth 0
:local uxPinned false
''' + rows(usb) + '''
:if ([:len $uxNew]!=64) do={:error "Unsupported image ID or architecture"}
:if (![/system device-mode get fetch]) do={:error "Terminal bridge needs fetch for a local health check"}
:local uxAddr [:tostr [/interface veth get [find where name="uvpn-main-veth"] address]]
:local uxIp [:toip [:pick $uxAddr 0 [:find $uxAddr "/"]]]
:if ([:typeof $uxIp]!="ip") do={:error "Invalid VETH address"}
:local uxUrl ("http://" . $uxIp . ":9091/api/native/upgrade-check")
:local uxStatus [:deserialize ([/tool fetch url=$uxUrl output=user as-value idle-timeout=5s]->"data") from=json options=json.no-string-conversion]
:if (($uxStatus->"ready")!=true || ($uxStatus->"trial")!=false || [:len ($uxStatus->"version")]=0) do={:error "Original panel is not ready"}
:set uxFrom ($uxStatus->"version")
'''
    if stream is None:
        worker = header + worker[worker.index(':local uxRoot '):].replace("@USB_LOCATION@", "")
    else:
        variant=stream.get("platform","armv7")
        cpu=variant.removesuffix("-upx")
        if cpu not in ("armv7","arm64","386","amd64"):
            raise ValueError("Unsupported stream platform")
        name = f"universal-vpn-core-{variant}.tar"
        prev, nxt = (release(v)[name] for v in ("0.91b", VERSION))
        if not (stream["source"] == prev["image_id"] and stream["target"] == nxt["image_id"]
                and stream["old_layer"] == prev["layer_sha256"] and stream["build"] == VERSION
                and all(re.fullmatch("[0-9a-f]{64}", stream[k]) for k in ("seed","helper"))):
            raise ValueError("This terminal adapter requires pinned 0.91b and 0.93b")
        for key, value in dict(OLD=prev["image_id"], NEW=nxt["image_id"],
                               IMAGE=f"golddragon86/universal-vpn-core:{VERSION}-{variant}",
                               ARCH=cpu, PLATFORM=variant,
                               ENTRY="pc-ingress.sh" if cpu in ("386","amd64") else "native-entrypoint.sh",
                               NEED=max(80,launch(variant)+40)*1048576, LAUNCH=launch(variant)*1048576, PAYLOAD=nxt["sizes"]["files"],
                               BLOCKS=nxt["sizes"]["blocks_4k"], SOURCE_BLOCKS=prev["sizes"]["blocks_4k"],
                               SEED=stream["seed"], HELPER=stream["helper"], BUILD=VERSION,
                               OLD_LAYER=prev["layer_sha256"], STAGED="true", PINNED="false").items():
            worker = worker.replace(f"@{key}@",str(value))
        worker = worker.replace('"@JOB@"','[:rndstr length=32 from="0123456789abcdef"]')
        worker = worker.replace(':local uxRoot ""',':local uxFrom "0.91b"\n'+
                                header[header.index(':if (![/system device-mode get fetch]'):] + ':local uxRoot ""')
    verify = ''':local uxReady do={
    :local hits 0
    :for tick from=1 to=50 do={
        :delay 2s
        :local good false
        :if ([/container get $item running]=true) do={
            :do {
                :local reply [/tool fetch url=$url output=user as-value idle-timeout=3s]
                :local info [:deserialize ($reply->"data") from=json options=json.no-string-conversion]
                :if (($info->"ready")=true && ($info->"trial")=false && ($info->"version")=$version) do={:set good true}
            } on-error={}
        }
        :if ($good) do={:set hits ($hits + 1)} else={:set hits 0}
        :if ($hits=3) do={:return true}
    }
    :return false
}
'''
    worker = worker[:worker.index(':local uxReady do=')] + verify + worker[worker.index(':local uxRestoreConfig do='):]
    worker = worker.replace('receipt=$uxReceipt expected=($uxPrefix . "trial")',f'url=$uxUrl version="{VERSION}"')
    worker = worker.replace('receipt=$uxReceipt expected=($uxPrefix . "restoring")','url=$uxUrl version=$uxFrom')
    # Older panels cannot acknowledge a receipt. Keep the independent cleanup
    # of the stream mounts, including when a run ends before snapshot creation.
    start = worker.index(':if ([:typeof $uxReceipt]="id")')
    end = worker.index('} on-error={:log warning "UvpnC RAM: cannot record final status"}\n}', start)
    worker = worker[:start] + worker[worker.index('\n}',end)+2:]
    if stream is None and not usb:
        # Only the known permanent size delta may consume extra disk. Never
        # reserve a second on-disk root or count a transient RAM allocation.
        worker = worker.replace('($uxRemaining + 65536)', '($uxRemaining + $uxGrowth + 65536)')
        worker = worker.replace('$uxFreeStart<1048576', '$uxFreeStart<(1048576 + $uxGrowth)')
        worker = worker.replace('$uxTargetBlocks>$uxBlocks)', '$uxTargetBlocks>$uxBlocks+$uxGrowth)')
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
    if usb:
        prompt = prompt.replace('RAM after stop: ', 'USB space required: ').replace('($uxNeed / 1048576)', '(($uxNeed + 1048575) / 1048576)')
    preflight = preflight.replace(':local uxJob', '''
:global uvpnRamConfirm
:local uxAllowed ($uvpnRamConfirm="UPDATE-0.93b")
:set uvpnRamConfirm
:local uxJob''',1)
    # Execute in the caller's session. Launch the import with :execute from
    # RouterOS for an independent job, as documented alongside this file.
    text = preflight + prompt + ':onerror uxWhy in={' + transition
    if usb:
        text = text.replace("uvpnRamConfirm","uvpnUsbConfirm")
    assert '@' not in text and 'expected=(' not in text and len(text) < 60000
    return re.sub(r"(?m)^[ \t]+$", "", text)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('output', type=Path)
    method=cli.add_mutually_exclusive_group()
    method.add_argument('--stream',type=Path,help="Matching stream helper ids.json")
    method.add_argument('--usb',action='store_true',help="Keep the running installation on USB during download")
    args=cli.parse_args()
    target=args.output
    target.parent.mkdir(parents=True,exist_ok=True)
    target.write_bytes(render(json.loads(args.stream.read_bytes()) if args.stream else None, args.usb).encode("ascii"))
