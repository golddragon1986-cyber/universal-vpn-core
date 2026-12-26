#!/usr/bin/env python3
"""Build standalone RouterOS PC/CHR kits, never reuse the ARM platform layers."""
import argparse
import subprocess
import tempfile
import io
import json
from pathlib import Path
import re
import tarfile

from build_release_076 import ENTRY, FLAGS, pack
from build_release_077 import NOTICES
from build_veth_preview import ASSETS, PANEL, STAMP, check, sha, package, unpack, verified
from veth import render as installer

HERE = Path(__file__).resolve().parent
VERSION = "0.9b"
PC_ENTRY = "usr/local/bin/pc-ingress.sh"
TARGETS = {"amd64": ("x86_64", 2, 62), "386": ("x86", 1, 3)}


def binary(data, arch):
    _, cls, machine = TARGETS[arch]
    check(data[:7] == b"\x7fELF" + bytes([cls, 1, 1]) and
          data[18:20] == bytes([machine, 0]), "Wrong ELF target: " + arch)
    return data


def filesystem(raw, arch, updates):
    # Repack the dedicated guest's apk --root result, not the guest itself.
    out = io.BytesIO()
    seen = set()
    with tarfile.open(fileobj=io.BytesIO(raw)) as src, \
            tarfile.open(fileobj=out, mode="w", format=tarfile.GNU_FORMAT) as dst:
        for record in src:
            name = record.name.removeprefix("./").rstrip("/")
            if name in ("", "."):
                continue
            check(not name.startswith("/") and ".." not in name.split("/") and name not in seen and
                  not name.startswith(("etc/mihomo/", "home/", "root/", "tmp/", "run/secrets/")),
                  "Unexpected rootfs entry " + name)
            seen.add(name)
            content = None
            if record.isfile() or record.islnk():
                data = src.extractfile(record).read()
                if data.startswith(b"\x7fELF"):
                    binary(data, arch)
                record.type, record.linkname, record.size = tarfile.REGTYPE, "", len(data)
                content = io.BytesIO(data)
            else:
                check(record.issym() or record.isdir(), "Unsupported entry " + name)
            record.name, record.mtime, record.uname, record.gname = name, 0, "", ""
            dst.addfile(record, content)
        for key in ["sbin/ip", "bin/busybox", "usr/sbin/xtables-legacy-multi", "usr/sbin/nft",
                    "etc/ssl/certs/ca-certificates.crt", "lib/apk/db/installed"]:
            check(key in seen, "Incomplete Alpine installation " + key)
        for name in ("etc/mihomo", "usr/local/lib/mihomo-panel", "run/lock"):
            if name not in seen:
                rec = tarfile.TarInfo(name)
                rec.mode, rec.type = 0o755, tarfile.DIRTYPE
                dst.addfile(rec)
        for name, data in updates.items():
            check(name not in seen, "Unexpected file: " + name)
            rec = tarfile.TarInfo(name)
            rec.mode = 0o755 if name in ("mihomo", PANEL, ENTRY, PC_ENTRY) else 0o644
            rec.size = len(data)
            dst.addfile(rec, io.BytesIO(data))
        rec = tarfile.TarInfo("usr/local/bin/mihomo")
        rec.type, rec.mode, rec.linkname = tarfile.SYMTYPE, 0o777, "/mihomo"
        dst.addfile(rec)
    return out.getvalue()


def build(base, inputs, output, revision, upx):
    check(re.fullmatch(r"[a-f0-9]{40}", revision), "Expected revision")
    ref = HERE.parents[1] / "version/0.9b/universal-vpn"
    hashes = {line[66:]: line[:64] for line in (ref/"SHA256SUMS").read_text().splitlines()}
    origin = json.loads(verified(base/"BUILD-INFO.json", hashes["BUILD-INFO.json"]))
    name = "universal-vpn-core-arm64.tar"
    layout, index, manifest, config, raw = unpack(verified(base/name, hashes[name]), origin["images"][name])
    with tarfile.open(fileobj=io.BytesIO(raw)) as source:
        notice = source.extractfile(NOTICES).read().replace(
            b"ARM64 also uses", b"Both x86 builds also use")
    check(not output.exists(), "Use a new folder")
    output.mkdir(parents=True)
    for f in (*ASSETS, "mihomo-meter-groups.patch"):
        (output/f).write_bytes(verified(base/f, hashes[f]))
    info = dict(version=VERSION, source_commit=revision, mihomo=origin["mihomo"], images={},
                alpine="3.25.1", component_updates=False, clean_install_required=True,
                component_abi=origin["component_abi"], core_patch="mihomo-meter-groups.patch")
    for cpu, (alpine, _, _) in TARGETS.items():
        path = inputs/alpine/"fs.raw"
        with tarfile.open(path) as t:
            check(t.extractfile("./etc/alpine-release").read().strip() == b"3.25.1", "Unexpected Alpine")
            check(t.extractfile("./etc/apk/arch").read().strip() == alpine.encode(), "Wrong apk arch")
        core = binary((inputs/("mihomo-"+cpu)).read_bytes(), cpu)
        panel = binary((inputs/("uvpnc-lab-"+cpu)).read_bytes(), cpu)
        check(b"uvpnc-accounting-dns-v1" in core and b"UVPNC-AX3-SUPERVISOR-1+REDIRECT-1" in panel,
              "Wrong core or panel")
        config["config"]["Env"] = [s for s in config["config"]["Env"] if not s.startswith("UVPNC_TCP_INGRESS=")]
        config["config"]["Env"].append("UVPNC_TCP_INGRESS=auto")
        config["config"]["Entrypoint"] = ["/bin/sh", "/"+PC_ENTRY]
        config["config"]["Labels"]["io.uvpnc.ingress"] = "auto"
        config["config"]["Labels"]["org.opencontainers.image.revision"] = revision
        config["architecture"] = cpu
        index["manifests"][0]["platform"] = {"os":"linux", "architecture":cpu}
        for suffix in ("", "-upx"):
            def select(stem, plain):
                if not suffix:
                    return plain
                cached = inputs/(stem+"-"+cpu+".upx")
                if not cached.exists():
                    return binary(pack(upx.resolve(), plain), cpu)
                blob = binary(cached.read_bytes(), cpu)
                with tempfile.TemporaryDirectory() as tmp:
                    (Path(tmp)/"packed").write_bytes(blob)
                    subprocess.run([upx.resolve(), "-q", "-d", "-o", "restored", "packed"],
                                   cwd=tmp, check=True, stdout=subprocess.DEVNULL)
                    check((Path(tmp)/"restored").read_bytes() == plain, "Stale UPX binary")
                return blob
            version = VERSION + suffix
            config["config"]["Labels"]["org.opencontainers.image.version"] = version
            config["history"][0]["created_by"] = "Universal VPN Core " + version + " / Alpine 3.25.1 / x86"
            files = {
                PANEL: select("uvpnc-lab", panel),
                "mihomo": select("mihomo", core),
                ENTRY: (HERE/"native-entrypoint.sh").read_bytes().replace(b"\r\n",b"\n"),
                PC_ENTRY: (HERE/"pc-ingress.sh").read_bytes().replace(b"\r\n",b"\n"),
                STAMP: (version+"\n").encode(),
                NOTICES: notice,
                "usr/share/LICENSE.mihomo": (output/"LICENSE.mihomo").read_bytes(),
            }
            layer = filesystem(path.read_bytes(), cpu, files)
            asset = f"universal-vpn-core-{cpu}{suffix}.tar"
            image_id = package(output/asset, layout, index, manifest, config, layer)
            data = (output/asset).read_bytes()
            row = dict(image_id=image_id, version=version, platform="linux/"+cpu, sha256=sha(data),
                       bytes=len(data), core_sha256=sha(core), panel_sha256=sha(panel),
                       layer_sha256=manifest["layers"][0]["digest"][7:],
                       sizes={"panel":len(files[PANEL]), "core":len(files["mihomo"])},
                       tcp_ingress="auto", rootfs_bytes=len(layer))
            if suffix:
                row.update(upx_flags=FLAGS, packed_core_sha256=sha(files["mihomo"]),
                           packed_panel_sha256=sha(files[PANEL]))
            check(unpack(data, row)[-1] == layer, "OCI verification")
            info["images"][asset] = row
            print(asset, len(data), image_id, flush=True)
    (output/"BUILD-INFO.json").write_bytes((json.dumps(info,indent=2)+"\n").encode())
    for name, text in installer.render(info,VERSION,pc=True).items():
        (output/name).write_bytes(text)
    (output/"README.md").write_bytes((HERE/"INSTALL-PC-0.9b.md").read_bytes().replace(b"\r\n", b"\n"))
    (output/"SHA256SUMS").write_bytes("".join(
        f"{sha(path.read_bytes())}  {path.name}\n" for path in sorted(output.iterdir())
        if path.is_file() and path.name != "SHA256SUMS").encode())


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("base", "inputs", "output", "upx"):
        cli.add_argument("--"+key, type=Path, required=True)
    cli.add_argument("--revision", required=True)
    build(**vars(cli.parse_args()))
