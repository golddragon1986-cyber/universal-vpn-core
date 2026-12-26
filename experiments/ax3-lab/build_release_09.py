#!/usr/bin/env python3
"""Rebuild all four REDIRECT images from the immutable, verified 0.83b layers."""
import argparse
import io
import json
import re
import tarfile
import zipfile
from pathlib import Path
import sys
from build_ac3_redirect import extra, DIRECTORY, FILES, CORE, BUNDLE
from build_ax3_redirect import METER2
from build_release_076 import ENTRY, FLAGS, CREATED
from build_release_077 import NOTICES
from build_release_08 import compressed, sums
from build_veth_preview import ASSETS, IMAGES, PANEL, STAMP, check, layer, package, sha, unpack, verified
from stage_update import check_binary
from veth import render as installer

HERE = Path(__file__).resolve().parent
VERSION = "0.9b"
BASE_SUMS = "86895c7f7478c6b13e54ecf451b3909b77f72d438bad4f457540f6b3755a2cfb"
sys.path.insert(0,str(HERE.parents[1]/"scripts"))
from upgrade09 import render as upgrade


def finish(output):
    info = json.loads((output/"BUILD-INFO.json").read_text())
    for name,payload in installer.render(info,VERSION).items():
        (output/name).write_bytes(payload)
    upgrade.emit(output,output)
    docs = ("README.md", "VALIDATION.md", "CHANGELOG.md")
    for name in docs:
        (output/name).write_bytes((upgrade.HERE/name).read_bytes().replace(b"\r\n",b"\n"))
    # One small download for the upgrade. The router selects a single TAR at preflight.
    with zipfile.ZipFile(output/"upgrade-083-to-09.zip", "w") as archive:
        for name in [file + ".rsc" for _,file in upgrade.ACTIONS] + list(docs):
            entry = zipfile.ZipInfo(name)
            entry.external_attr = 0o100644 << 16
            archive.writestr(entry, (output/name).read_bytes(), compress_type=zipfile.ZIP_DEFLATED)
    (output/"SHA256SUMS").write_bytes("".join(
        f"{sha(p.read_bytes())}  {p.name}\n" for p in sorted(output.iterdir()) if p.is_file() and p.name!="SHA256SUMS").encode())


def build(base, panels, legacy, upx, revision, output):
    check(re.fullmatch(r"[a-f0-9]{40}", revision), "Expected full commit")
    known = sums(verified(base / "SHA256SUMS", BASE_SUMS))
    info = json.loads(verified(base / "BUILD-INFO.json", known["BUILD-INFO.json"]))
    check(info["version"] == "0.83b" and info["images"].keys() == IMAGES.keys(), "Wrong baseline")
    programs = {}
    for arch, core_hash in (("armv7", CORE), ("arm64", METER2)):
        panel = (panels / ("uvpnc-lab-" + arch)).read_bytes()
        check_binary("panel", panel, arch)
        # LLVM can inline short command names as immediate comparison operands.
        check(all(s in panel for s in (VERSION.encode(), b"UVPNC-AX3-SUPERVISOR-1+REDIRECT-1",
            b"uvpnc-09-pending", b"UVPNC_COPY_083", b"UVPNC_TCP_INGRESS")), "Incompatible panel")
        programs[arch, "panel"] = panel
        programs[arch, "core"] = verified(panels / ("mihomo-" + arch), core_hash)
    check(not output.exists(), "Use a new output directory")
    packed = compressed(programs, upx)
    output.mkdir(parents=True)
    (output/"iptables-armv7-tools.tar").write_bytes(verified(legacy, BUNDLE))
    info.update(version=VERSION, created=CREATED, source_commit=revision, base_version="0.83b",
                component_updates=False, component_abi="UVPNC-AX3-SUPERVISOR-1+REDIRECT-1",
                upgrade_from="0.83b", clean_install_required=False,
                arm64_extra_patch="mihomo-meter-groups.patch")
    info.pop("panel_upgrade_from", None)
    for name in ASSETS:
        (output / name).write_bytes(verified(base / name, known[name]))
    (output / "mihomo-meter-groups.patch").write_bytes(
        (HERE.parents[1] / "patches/mihomo-meter-groups.patch").read_bytes().replace(b"\r\n", b"\n"))
    entry = (HERE / "native-entrypoint.sh").read_bytes().replace(b"\r\n", b"\n")
    for name, (arch, suffix) in IMAGES.items():
        old = info["images"][name]
        check(known[name] == old["sha256"], "Unexpected base image")
        layout, index, manifest, config, raw = unpack(verified(base / name, known[name]), old)
        files = packed if suffix else programs
        key = "packed_" if suffix else ""
        version = VERSION + suffix
        with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as tar:
            prev = tar.extractfile(ENTRY).read()
            notices = tar.extractfile(NOTICES).read()
            check(tar.getmember("usr/local/bin/mihomo").linkname == "/mihomo", "Core alias")
        updates = {
            PANEL: (old[key+"panel_sha256"], files[arch,"panel"]),
            "mihomo": (old[key+"core_sha256"], files[arch,"core"]),
            STAMP: (sha((old["version"]+"\n").encode()), (version+"\n").encode()),
            ENTRY: (sha(prev), entry),
            NOTICES: (sha(notices), notices.replace(b"Universal VPN Core 0.83b", b"Universal VPN Core 0.9b")
                      + b"\nSee bundled 0.83b source. ARM64 also uses mihomo-meter-groups.patch.\n"),
        }
        new, fingerprints, _ = layer(raw, updates)
        del raw
        arm = arch == "armv7"
        if arm:
            new = extra(new, legacy)
            with tarfile.open(fileobj=io.BytesIO(new),mode="r:") as tar:
                for item in [DIRECTORY]+[DIRECTORY+"/"+f for f in FILES]:
                    rec = tar.getmember(item)
                    md = rec.get_info()
                    md.pop("chksum", None)
                    fingerprints[item] = (md, sha(tar.extractfile(rec).read()) if rec.isfile() else None)
        mode = "redirect-legacy" if arm else "redirect"
        gc = 50 if arm else 100
        cfg = config["config"]
        check(cfg["Env"].count("GOGC=50") == 1, "Wrong Go environment")
        cfg["Env"] = [s for s in cfg["Env"] if not s.startswith("GOGC=")]
        cfg["Env"].extend([f"GOGC={gc}", "UVPNC_TCP_INGRESS="+mode])
        cfg["Labels"].update({"org.opencontainers.image.revision":revision,
                             "org.opencontainers.image.version":version,"io.uvpnc.ingress":mode})
        config["created"] = CREATED
        for h in config["history"]:
            h.update(created=CREATED,created_by=h["created_by"].replace(old["version"],version))
        target = output / name
        ident = package(target, layout, index, manifest, config, new)
        data = target.read_bytes()
        check(len(data)<=32*1024**2, "RAM disk capacity exceeded")
        row = dict(version=version, platform=old["platform"], image_id=ident, source_image_id=old["image_id"],
                   base_sha256=old["sha256"], layer_sha256=manifest["layers"][0]["digest"][7:],
                   panel_sha256=sha(programs[arch,"panel"]), core_sha256=sha(programs[arch,"core"]),
                   tcp_ingress=mode, gogc=gc, sha256=sha(data), bytes=len(data))
        if arm:
            row["legacy_sha256"] = FILES
        if suffix:
            row.update(packed_panel_sha256=sha(files[arch,"panel"]),packed_core_sha256=sha(files[arch,"core"]),
                       upx="upx 5.3.1",upx_flags=FLAGS)
        *actual, body = unpack(data,row)
        check(actual == [layout,index,manifest,config] and body==new,"OCI verification failed")
        _,_,row["sizes"] = layer(body, updates, fingerprints)
        info["images"][name] = row
        print(name, ident, len(data), flush=True)
    (output/"BUILD-INFO.json").write_bytes((json.dumps(info,indent=2)+"\n").encode("utf-8"))
    finish(output)


if __name__=="__main__":
    cli=argparse.ArgumentParser(description=__doc__)
    for key in ("base","panels","legacy","upx","output"):
        cli.add_argument("--"+key,type=Path,required=True)
    cli.add_argument("--revision",required=True)
    build(**vars(cli.parse_args()))
