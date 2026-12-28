"""Shared release contract for the builder and the offline RouterOS bridge."""
import json
from pathlib import Path
import re

CONTRACT = json.loads(Path(__file__).with_name("update-contract.json").read_bytes())


def version_key(version):
    if not re.fullmatch(r"[0-9]{1,4}\.[0-9]{1,6}b", version):
        raise ValueError("Invalid UvpnC version")
    a, b = version[:-1].split(".")
    return int(a), int(b.ljust(6, "0"))


def manifest(version):
    version_key(version)
    path = Path(__file__).resolve().parents[2] / "version" / version / "universal-vpn/BUILD-INFO.json"
    d = json.loads(path.read_bytes())
    if d["version"] != version or d.get("clean_install_required") is not False:
        raise ValueError("Cannot reuse data for this release")
    if version in CONTRACT["historical"]:
        if "update" in d:
            raise ValueError("Unexpected override of a historical contract")
    else:
        policy = d.get("update", {})
        if (any(policy.get(k) != CONTRACT["template"][k] for k in ("schema", "data", "health"))
                or type(policy.get("allow_downgrade")) is not bool or not d.get("min_image_version")):
            raise ValueError("Missing or incompatible update contract")
    return d


def check_image(version, variant, image):
    suffix = "-upx" if variant.endswith("-upx") else ""
    platform = "linux/" + variant.removesuffix("-upx").replace("armv7", "arm/v7")
    sizes = image["sizes"]
    if (image["platform"] != platform or image["version"] != version + suffix
            or not re.fullmatch("[0-9a-f]{64}", image["image_id"])
            or not 1048576 <= image["bytes"] <= 48 * 1048576
            or not 1048576 <= sizes["files"] <= sizes["blocks_4k"] <= 104 * 1048576
            or sizes["blocks_4k"] % 4096):
        raise ValueError("Invalid manifest entry for " + variant)
