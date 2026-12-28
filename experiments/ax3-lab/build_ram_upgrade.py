"""Render a self-contained terminal bridge for pre-RAM UvpnC images."""
import argparse
import json
from pathlib import Path
import re

HERE = Path(__file__).resolve().parent
VERSION = "0.92b"
OLD = ("0.9b", "0.91b")
TEMPLATE = HERE / "rust/src/router/image_ram.rsc"


def release(version):
    path = HERE.parents[1] / "version" / version / "universal-vpn/BUILD-INFO.json"
    d = json.loads(path.read_text(encoding="utf-8-sig"))
    assert d["version"] == version
    return d["images"]


def rows():
    current = release(VERSION)
    results = []
    for source in OLD:
        previous = release(source)
        for variant in ["arm64", "arm64-upx", "armv7", "armv7-upx"]:
            key = "universal-vpn-core-" + variant + ".tar"
            old, new = previous[key], current[key]
            assert new["platform"] == old["platform"]
            assert 0 < new["sizes"]["files"] <= old["sizes"]["files"]
            assert all(re.fullmatch("[0-9a-f]{64}", x["image_id"]) for x in (old, new))
            cpu = "arm64" if variant.startswith("arm64") else "arm"
            need = (144 if cpu == "arm64" else 128) if variant.endswith("-upx") else 160
            results.append(f':if ($uxOld="{old["image_id"]}" && $uxArch="{cpu}") do={{\n'
                           f'    :set uxNew "{new["image_id"]}"\n'
                           f'    :set uxImage "golddragon86/universal-vpn-core:{VERSION}-{variant}"\n'
                           f'    :set uxPayload {new["sizes"]["files"]}\n'
                           f'    :set uxTargetBlocks {new["sizes"]["blocks_4k"]}\n'
                           f'    :set uxNeed {need * 1048576}\n'
                           f'    :set uxFrom "{source}"\n}}')
    return "\n".join(results)


def render():
    worker = TEMPLATE.read_text(encoding="ascii")
    # Existing public releases do not yet acknowledge jobs via REST. In the
    # terminal variant only, verify three replies from their existing API.
    header = '''{
:local uxJob [:rndstr length=32 from="0123456789abcdef"]
:local uxOriginalSet [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $uxOriginalSet]!=1) do={:error "Expected a running UvpnC installation"}
:local uxOld [/container get $uxOriginalSet image-id]
:local uxArch [/system resource get architecture-name]
:local uxNew ""
:local uxFrom ""
:local uxImage ""
:local uxNeed 0
:local uxPayload 0
:local uxTargetBlocks 0
:local uxPinned false
''' + rows() + '''
:if ([:len $uxNew]!=64) do={:error "Expected an official 0.9b or 0.91b ARM image"}
:if (![/system device-mode get fetch]) do={:error "Terminal bridge needs fetch for a local health check"}
:local uxAddr [:tostr [/interface veth get [find where name="uvpn-main-veth"] address]]
:local uxIp [:toip [:pick $uxAddr 0 [:find $uxAddr "/"]]]
:if ([:typeof $uxIp]!="ip") do={:error "Invalid VETH address"}
:local uxUrl ("http://" . $uxIp . ":9091/api/native/upgrade-check")
'''
    worker = header + worker[worker.index(':local uxRoot '):]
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
    worker = worker[:worker.index(':if ([:typeof $uxReceipt]="id")')] + worker[worker.index(':if ([:typeof $uxRam]="id" && !$uxKeep)'):]
    # A one-shot operator confirmation is consumed before any asynchronous work.
    preflight, transition = worker.split(':onerror uxWhy in={')
    prompt = ''':put ("UvpnC " . $uxFrom . " -> " . $uxImage . " | RAM after stop: " . ($uxNeed / 1048576) . " MiB")
:foreach uxHost in={"registry-1.docker.io";"auth.docker.io";"production.cloudfront.docker.com"} do={
    :local resolved [:resolve domain-name=$uxHost type=ipv4]
    :if ($resolved in 198.18.0.0/16 && [:len [/ip route find where dst-address="198.18.0.0/16" and comment="uvpn-main: routing" and disabled=no]]>0) do={
        :local hostRoute ([:tostr $resolved] . "/32")
        :if ([:len [/ip route find where dst-address=$hostRoute and active=yes and routing-table="main"]]=0) do={ :error ("Registry DNS depends on this VPN. Check upstream DNS for " . $uxHost) }
    }
}
:if (!$uxAllowed) do={:error "Check only. Back up your data, finish pending jobs and drafts, keep power on. Set uvpnRamConfirm to UPDATE-0.92b for this operation."}
'''
    preflight = preflight.replace('{\n:local uxJob', '''{
:global uvpnRamConfirm
:local uxAllowed ($uvpnRamConfirm="UPDATE-0.92b")
:set uvpnRamConfirm
:local uxJob''',1)
    # Execute in the caller's session. Launch the import with :execute from
    # RouterOS for an independent job, as documented alongside this file.
    text = preflight + prompt + ':onerror uxWhy in={' + transition
    assert '@' not in text and 'expected=(' not in text and len(text) < 60000
    return text


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('output', type=Path)
    target=cli.parse_args().output
    target.parent.mkdir(parents=True,exist_ok=True)
    target.write_bytes(render().encode("ascii"))
