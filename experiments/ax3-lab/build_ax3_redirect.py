#!/usr/bin/env python3
"""Repack only the local ARM64, non-UPX 0.83b image for hAP ax3."""
import argparse
import json
import re
from pathlib import Path
from build_veth_preview import PANEL, check, layer, package, sha, unpack, verified

NAME = "universal-vpn-core-arm64.tar"
OUT = "uvpnc-0.83b-ax3-redirect-arm64.tar"
BASE = "b7d61a4b6ba49d319330423d695f1b276a8e5404fa7f1db4a2f66be26efae754"
METER2 = "5a566f5299033c25cf3b4d565dd7f080aa38983755fe8be88f909e064f939a24"


def build(base, panel, core, revision, dest):
    check(re.fullmatch(r"[a-f0-9]{40}", revision), "Expected source revision")
    meta = json.loads((base/"BUILD-INFO.json").read_text())["images"][NAME]
    check(meta["platform"] == "linux/arm64" and meta["version"] == "0.83b", "Wrong base")
    layout, index, manifest, config, raw = unpack(verified(base/NAME, BASE), meta)
    mihomo = verified(core, METER2)
    app = panel.read_bytes()
    check(app[:6] == b"\x7fELF\x02\x01" and app[18:20] == b"\xb7\0", "Not ARM64")
    check(all(k in app for k in (b"UVPNC_TCP_INGRESS", b"UVPNC-AX3-SUPERVISOR-1", b"0.83b")),
          "Unexpected panel")
    updates = {PANEL: (meta["panel_sha256"],app), "mihomo": (meta["core_sha256"],mihomo)}
    new, fingerprints, sizes = layer(raw, updates)
    cfg = config["config"]
    check(cfg["Env"].count("GOGC=50") == 1, "Unexpected Go defaults")
    cfg["Env"] = [s for s in cfg["Env"] if not s.startswith("GOGC=")]
    cfg["Env"].extend(["GOGC=100", "UVPNC_TCP_INGRESS=redirect"])
    cfg["Labels"].update({"org.opencontainers.image.revision":revision,
                          "org.opencontainers.image.title":"Universal VPN Core ax3 REDIRECT",
                          "io.uvpnc.variant":"ax3-redirect-meter2"})
    dest.mkdir(exist_ok=True, parents=True)
    target=dest/OUT
    image_id=package(target, layout, index, manifest, config, new)
    payload=target.read_bytes()
    info=dict(version="0.83b", variant="ax3-redirect-meter2", platform="linux/arm64",
              source_commit=revision, core_sha256=METER2, panel_sha256=sha(app), base_sha256=BASE,
              sha256=sha(payload), image_id=image_id, bytes=len(payload), sizes=sizes,
              layer_sha256=manifest["layers"][0]["digest"].split(":")[1])
    *saved, reread=unpack(payload, info)
    check(saved == [layout,index,manifest,config], "Unexpected OCI settings")
    _,_,measured=layer(reread, updates, fingerprints)
    check(measured == sizes and new == reread, "Rootfs verification failed")
    (dest/"BUILD-INFO.json").write_text(json.dumps(info,indent=2)+"\n",encoding="utf-8")
    (dest/"SHA256SUMS").write_text(f"{info['sha256']}  {OUT}\n",encoding="ascii")
    print(OUT,info["bytes"],info["sha256"])


if __name__=="__main__":
    arg=argparse.ArgumentParser(description=__doc__)
    for k in ("base","panel","core","dest"):
        arg.add_argument("--"+k,required=True,type=Path)
    arg.add_argument("--revision",required=True)
    build(**vars(arg.parse_args()))
