"""Verify the assembled offline directory without extracting or executing any target file."""
import io
import json
from pathlib import Path
import sys
import tarfile

HERE = Path(__file__).resolve().parent
LAB = HERE.parents[1] / "experiments/ax3-lab"
sys.path.insert(0, str(LAB))
from build_release_09 import (CORE, DIRECTORY, ENTRY, FILES, IMAGES, METER2, PANEL, STAMP,
                              VERSION, check, installer, sha, unpack, upgrade, verified)


def verify_image(folder, name, item):
    arch, suffix = IMAGES[name]
    arm = arch == "armv7"
    *_, cfg, raw = unpack(verified(folder / name, item["sha256"]), item)
    env = cfg["config"]["Env"]
    for key, value in (("GOGC=", "50" if arm else "100"),
                       ("UVPNC_TCP_INGRESS=", "redirect-legacy" if arm else "redirect")):
        check([v for v in env if v.startswith(key)] == [key + value], name + " " + key)
    check(item["core_sha256"] == (CORE if arm else METER2), "Wrong Mihomo build")
    prefix = "packed_" if suffix else ""
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as layer:
        check(layer.extractfile(STAMP).read() == (VERSION + suffix + "\n").encode(), "Wrong stamp")
        entry = (LAB / "native-entrypoint.sh").read_bytes().replace(b"\r\n", b"\n")
        check(layer.extractfile(ENTRY).read() == entry, "Entrypoint mismatch")
        check(layer.getmember("usr/local/bin/mihomo").linkname == "/mihomo", "Mihomo alias")
        for path, key in ((PANEL, "panel_sha256"), ("mihomo", "core_sha256")):
            check(sha(layer.extractfile(path).read()) == item[prefix + key], name + " " + path)
        expected = {DIRECTORY + "/" + key: digest for key, digest in FILES.items()} if arm else {}
        actual = {m.name: sha(layer.extractfile(m).read()) for m in layer
                  if m.isfile() and m.name.startswith(DIRECTORY + "/")}
        check(actual == expected, "Wrong legacy payload")
    print(name, item["image_id"], "OK")


def verify(folder):
    expected = "".join(f"{sha(p.read_bytes())}  {p.name}\n" for p in sorted(folder.iterdir())
                       if p.is_file() and p.name != "SHA256SUMS")
    check((folder / "SHA256SUMS").read_bytes() == expected.encode(), "Package hash mismatch")
    info = json.loads((folder / "BUILD-INFO.json").read_text())
    for name, data in installer.render(info, VERSION).items():
        check((folder / name).read_bytes() == data, name)
    for op, name in upgrade.ACTIONS:
        check((folder / (name + ".rsc")).read_bytes() == upgrade.render(folder, op), name)
    for name, item in info["images"].items():
        verify_image(folder, name, item)


if __name__ == "__main__":
    verify(Path(sys.argv[1]))
