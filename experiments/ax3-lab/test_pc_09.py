"""Verify the offline x86 kits without running target programs on the host."""
import io
import json
from pathlib import Path
import sys
import tarfile

from build_pc_09 import TARGETS, PC_ENTRY, PANEL, STAMP, ENTRY, VERSION, binary, installer
from build_veth_preview import check, sha, unpack, verified


def verify(folder):
    expected = dict((line[66:], line[:64]) for line in (folder / "SHA256SUMS").read_text().splitlines())
    check(set(expected) == {p.name for p in folder.iterdir() if p.name != "SHA256SUMS"}, "Inventory mismatch")
    for name, digest in expected.items():
        check(Path(name).name == name, "Bad name")
        verified(folder / name, digest)
    info = json.loads((folder / "BUILD-INFO.json").read_bytes())
    check(info["clean_install_required"] and not info["component_updates"], "Unexpected migration settings")
    scripts = installer.render(info, VERSION, pc=True)
    for name, data in scripts.items():
        check((folder / name).read_bytes() == data, name)
    script = scripts["01-install.rsc"].decode()
    check("armv7" not in script and "0.83b" not in script and "uvpn09ram" in script, "Wrong install family")
    check('($arch="x86_64")' in script and ':set model "amd64"' in script, "Missing CHR target")
    identifiers = set()
    for name, row in info["images"].items():
        check(row["image_id"] in script and str(row["bytes"]) in script, "Unpinned archive")
        _, _, _, cfg, raw = unpack((folder / name).read_bytes(), row)
        cpu = cfg["architecture"]
        check(cpu in TARGETS and row["platform"] == "linux/" + cpu, "Architecture")
        check(cfg["config"]["Entrypoint"] == ["/bin/sh", "/" + PC_ENTRY], "Entrypoint")
        check("UVPNC_TCP_INGRESS=auto" in cfg["config"]["Env"], "Wrong TCP mode")
        with tarfile.open(fileobj=io.BytesIO(raw)) as layer:
            members = layer.getnames()
            check(len(members) == len(set(members)), "Duplicate paths")
            check(not any(p.startswith("etc/mihomo/") for p in members), "Contains user data")
            check(layer.extractfile(STAMP).read().decode().strip() == row["version"], "Version")
            check(layer.getmember("usr/local/bin/mihomo").linkname == "/mihomo", "Mihomo alias")
            for key in (ENTRY, PC_ENTRY):
                check(layer.extractfile(key).read() == Path(__file__).with_name(Path(key).name).read_bytes().replace(b"\r\n",b"\n"), "Old entrypoint")
            for path, key in ((PANEL, "panel"), ("mihomo", "core")):
                blob = binary(layer.extractfile(path).read(), cpu)
                prefix = "packed_" if "-upx" in name else ""
                check(sha(blob) == row[prefix + key + "_sha256"], "Bad binary")
        identifiers.add(row["image_id"])
        print(name, "OK")
    check(len(identifiers) == 4, "Expected four distinct images")


if __name__ == "__main__":
    verify(Path(sys.argv[1]))
