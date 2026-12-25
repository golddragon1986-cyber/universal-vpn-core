#!/usr/bin/env python3
"""Local 0.83b ARMv7 REDIRECT image, using the exact lab kernel and legacy tools."""
import argparse
import io
import json
import re
import tarfile
from pathlib import Path
from build_veth_preview import PANEL, check, layer, package, sha, unpack, verified

NAME = "universal-vpn-core-armv7.tar"
OUT = "uvpnc-0.83b-ac3-redirect-armv7.tar"
BASE = "df231390f441b26f2a93cc25d44cf60f26a0e4d82197ae4e5240b7814f982768"
CORE = "6a7cc95ec05929fdf48fc3645d70f9b2db6f1a5aac276f9c4d492f78662cbdfa"
BUNDLE = "4e3404bba2028481c2f413952fe7b738a024917ae35af4b54472c700429d6a77"
DIRECTORY = "usr/local/lib/uvpnc-iptables"
FILES = {"xtables-legacy-multi": "79129cf1028d117ff5cf1bcc5d8631460c04c2785b75d3006bf06bb518dc5e3c",
         "libip4tc.so.2": "846bc39fa68db4c1488ac1f71b45b3d0e8cba0936065b51fac68d73f5c8fc1d9",
         "libip6tc.so.2": "d6030317110d9d21d6dde6dc0a72eff37bf3ed5c251fff7f2d3b2f81842b935c"}


def extra(raw, bundle):
    out = io.BytesIO(raw)
    with tarfile.open(fileobj=io.BytesIO(verified(bundle, BUNDLE)), mode="r:") as tools, \
            tarfile.open(fileobj=out, mode="a:", format=tarfile.GNU_FORMAT) as root:
        check(set(tools.getnames()) == set(FILES), "Unexpected archive entries")
        check(not any(m.name.startswith(DIRECTORY) for m in root), "Tool directory in use")
        directory = tarfile.TarInfo(DIRECTORY)
        directory.type, directory.mode = tarfile.DIRTYPE, 0o755
        root.addfile(directory)
        for name, digest in FILES.items():
            member = tools.getmember(name)
            check(member.isfile(), "Not a file")
            data = tools.extractfile(member).read()
            check(sha(data) == digest and data[:6] == b"\x7fELF\x01\x01" and data[18:20] == b"\x28\x00",
                  "Unexpected ARMv7 tool")
            entry = tarfile.TarInfo(DIRECTORY + "/" + name)
            entry.mode = 0o755 if name.startswith("xtables") else 0o644
            entry.size = len(data)
            root.addfile(entry, io.BytesIO(data))
    return out.getvalue()


def build(base, panel, bundle, revision, dest):
    check(re.fullmatch(r"[a-f0-9]{40}", revision), "Expected revision")
    meta = json.loads((base/"BUILD-INFO.json").read_text())["images"][NAME]
    check(meta["platform"] == "linux/arm/v7" and meta["version"] == "0.83b", "Unexpected base")
    layout, index, manifest, config, raw = unpack(verified(base/NAME, BASE), meta)
    app = panel.read_bytes()
    check(app[:6] == b"\x7fELF\x01\x01" and app[18:20] == b"\x28\0", "Not ARMv7")
    check(all(k in app for k in (b"redirect-legacy", b"UVPNC-AX3-SUPERVISOR-1", b"0.83b")),
          "Unexpected panel")
    updates = {PANEL: (meta["panel_sha256"],app)}
    new, fingerprints, _ = layer(raw, updates)
    check(fingerprints["mihomo"][1] == CORE, "Mihomo changed")
    new = extra(new, bundle)
    cfg = config["config"]
    check("GOGC=50" in cfg["Env"], "Unexpected GOGC")
    cfg["Env"].append("UVPNC_TCP_INGRESS=redirect-legacy")
    cfg["Labels"].update({"org.opencontainers.image.revision":revision,
                          "org.opencontainers.image.title":"Universal VPN Core ac3 REDIRECT",
                          "io.uvpnc.variant":"ac3-redirect-legacy"})
    dest.mkdir(exist_ok=True, parents=True)
    target=dest/OUT
    image_id=package(target, layout, index, manifest, config, new)
    payload=target.read_bytes()
    info=dict(version="0.83b", variant="ac3-redirect-legacy", platform="linux/arm/v7",
              source_commit=revision, core_sha256=CORE, panel_sha256=sha(app), base_sha256=BASE,
              sha256=sha(payload), image_id=image_id, bytes=len(payload), legacy_sha256=FILES,
              layer_sha256=manifest["layers"][0]["digest"].split(":")[1])
    *saved, reread=unpack(payload, info)
    check(saved == [layout,index,manifest,config] and new == reread, "Unexpected OCI settings")
    with tarfile.open(fileobj=io.BytesIO(reread),mode="r:") as archive:
        for name, digest in FILES.items():
            item=archive.getmember(DIRECTORY+"/"+name)
            check(item.isfile() and item.uid==0 and sha(archive.extractfile(item).read())==digest,"Tool mismatch")
        for name in [DIRECTORY]+[DIRECTORY+"/"+item for item in FILES]:
            m=archive.getmember(name)
            metadata=m.get_info()
            metadata.pop("chksum",None)
            fingerprints[name]=(metadata,sha(archive.extractfile(m).read()) if m.isfile() else None)
    _,_,info["sizes"]=layer(reread,updates,fingerprints)
    (dest/"BUILD-INFO.json").write_text(json.dumps(info,indent=2)+"\n",encoding="utf-8")
    (dest/"SHA256SUMS").write_text(f"{info['sha256']}  {OUT}\n",encoding="ascii")
    print(OUT,info["bytes"],info["sha256"])


if __name__=="__main__":
    arg=argparse.ArgumentParser(description=__doc__)
    for k in ("base","panel","bundle","dest"):
        arg.add_argument("--"+k,required=True,type=Path)
    arg.add_argument("--revision",required=True)
    build(**vars(arg.parse_args()))
