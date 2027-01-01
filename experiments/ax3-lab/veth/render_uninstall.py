"""Build the interactive uninstall launcher from immutable release files.

Run with --write when extending the list of verified installers. The default
checks that the committed launcher matches the pinned tree and profile catalog.
"""
import argparse
import gzip
import hashlib
import json
from pathlib import Path
import re
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
PIN = "af78b98d821810ffb090fa487cc1bd8b7a1fa41b"
NAMES = ("01-install.rsc", "02-enable-routing.rsc", "03-disable-routing.rsc",
         "04-uninstall.rsc", "05-profile.rsc")
RELEASES = ("0.91b", "0.92b", "0.93b", "0.94b", "0.95rc", "0.95b",
            "0.96b", "0.97b", "0.971b", "0.98b")


def blob(path):
    return subprocess.check_output(["git", "-C", str(ROOT), "show", f"{PIN}:{path}"])


def pins(files):
    return "{" + ";".join(
        f'"{name}"="{hashlib.sha512(data).hexdigest()}"'
        for name, data in files.items()
    ) + "}"


def render():
    catalog = json.loads(gzip.decompress(blob(
        "experiments/ax3-lab/rust/src/router/profile_catalog.gz")))
    selection, confirmations = [], []
    for version in RELEASES:
        prefix = f"version/{version}/universal-vpn/"
        marker = "uvpnc-" + version
        sums = dict(line.split("  ", 1)[::-1] for line in
                    blob(prefix + "SHA256SUMS").decode().splitlines() if line)
        files = {name: blob(prefix + name) for name in NAMES if name in sums}
        assert set(NAMES[:4]) <= files.keys()
        for name, data in files.items():
            assert hashlib.sha256(data).hexdigest() == sums[name], prefix + name
        step = files[NAMES[3]].decode("ascii")
        flag = re.search(r"(?m)^:global (uvpnRemove[0-9a-z]+)$", step)[1]
        assert '$' + flag + f' != "DELETE-{version}"' in step and f":set {flag}\n" in step
        assert marker in step and "Another container uses the installation folder" in step
        selection += [f':if ($original="{marker}") do={{', f'    :set release "{version}"']
        if marker in catalog["versions"]:
            # The panel and the optional 0.97b kit keep the original marker.
            updated = catalog["versions"][marker]["files"]
            upgraded = {NAMES[0]: files[NAMES[0]], NAMES[4]: catalog["step"].encode()}
            upgraded.update(zip(NAMES[1:4], (s.encode() for s in updated), strict=True))
            assert marker in updated[2] and f":set {flag}\n" in updated[2]
            selection += ["    :if ($profiled) do={", "        :set upgraded true",
                          "        :set hashes " + pins(upgraded), "    } else={",
                          "        :set hashes " + pins(files), "    }"]
        else:
            assert "UVPNC_INSTALL_PROFILE" in step and NAMES[4] in files
            selection += ['    :if (!$profiled) do={ :error "Missing installation profile" }',
                          "    :set hashes " + pins(files)]
        if "uvpn-guard/v1" not in step:
            selection.append("    :set checkOldGuard true")
        selection.append("}")
        confirmations.append(f':if ($release="{version}") do={{ :global {flag} "DELETE-{version}" }}')
    output = (HERE / "uninstall-online.rsc.in").read_text(encoding="ascii")
    zip_step = catalog["step"].replace("0.971b", "0.97b", 1).encode()
    for key, value in (("@COMMIT@", PIN), ("@ZIP05@", hashlib.sha512(zip_step).hexdigest()),
                       ("# @HASHES@", "\n".join(selection)),
                       ("# @CONFIRM@", "\n".join(confirmations))):
        assert output.count(key) == 1
        output = output.replace(key, value)
    assert len(output) < 60000 and len(max(output.splitlines(), key=len)) < 1000
    return output.encode("ascii")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true")
    args = parser.parse_args()
    target = ROOT / "scripts/uninstall.rsc"
    data = render()
    if args.write:
        target.write_bytes(data)
    if target.read_bytes() != data:
        raise SystemExit("Regenerate scripts/uninstall.rsc with --write")
    print(f"{len(RELEASES)} releases, {len(data)} bytes, SHA-512 {hashlib.sha512(data).hexdigest()}")
