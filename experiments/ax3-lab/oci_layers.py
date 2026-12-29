"""Deterministic, disjoint UvpnC OCI layers and their validation.

There is deliberately no general-purpose overlay merger. Our three layers
never shadow one another and contain neither whiteouts nor hard links.
"""
import copy
import gzip
import hashlib
import io
import posixpath
import tarfile

NAMES = ("base", "core", "panel")
MEDIA = "application/vnd.oci.image.layer.v1.tar+gzip"
MIB = 1024 * 1024


def registry_row(row):
    """Select the immutable registry identity without changing the GitHub row."""
    spec = row.get("registry")
    if spec is None:
        return row
    fields = {"image_id", "bytes", "sha256", "layers"}
    if (not isinstance(spec, dict) or set(spec) != fields or "layers" in row
            or "layer_sha256" not in row or spec["image_id"] == row["image_id"]
            or spec["sha256"] == row["sha256"] or len(spec["layers"]) != 3):
        raise ValueError("Invalid registry layout")
    return {k:v for k,v in row.items() if k not in ("registry","layer_sha256")} | spec


def image_path(folder, name, row):
    return (folder / "registry" if "registry" in row else folder) / name


def digest(data):
    return hashlib.sha256(data).hexdigest()


def role(name):
    if name == "mihomo":
        return "core"
    if name == "usr/local/bin/uvpnc-lab" or name.startswith("usr/local/lib/mihomo-panel/"):
        return "panel"
    return "base"


def members(archive, seen, wanted=None):
    for entry in archive:
        path = entry.name
        if (not path or path in seen or path.startswith("/") or posixpath.normpath(path) != path
                or any(c in ("", ".", "..") or c.startswith(".wh.") for c in path.split("/"))
                or not (entry.isfile() or entry.issym() or entry.isdir())
                or wanted is not None and role(path) != wanted):
            raise ValueError(f"Unexpected or overlapping {wanted} member {path!r}")
        seen.add(path)
        yield entry


def write_part(source, entries):
    result = io.BytesIO()
    with tarfile.open(fileobj=result, mode="w", format=tarfile.GNU_FORMAT) as tar:
        for entry in sorted(entries, key=lambda x: x.name):
            item = copy.copy(entry)
            item.mtime = 0
            item.uname = item.gname = ""
            item.pax_headers = {}
            tar.addfile(item, source.extractfile(entry) if item.isfile() else None)
    return result.getvalue()


def split(raw):
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as source:
        groups = {name: [] for name in NAMES}
        for entry in members(source, set()):
            groups[role(entry.name)].append(entry)
        for name, entries in groups.items():
            if not entries:
                raise ValueError("Missing layer " + name)
            data = write_part(source, entries)
            # Fixed gzip header, including the operating-system byte.
            target = io.BytesIO()
            with gzip.GzipFile(filename="", mode="wb", fileobj=target, compresslevel=9, mtime=0) as gz:
                gz.write(data)
            packed = target.getvalue()
            yield packed, dict(name=name, sha256=digest(packed), diff_id=digest(data),
                               bytes=len(packed), blocks_4k=blocks(entries))


def blocks(entries):
    return sum((e.size + 4095) // 4096 * 4096 for e in entries if e.isfile())


def read_layers(manifest, config, row, blob):
    layers = manifest["layers"]
    hashes = config["rootfs"]["diff_ids"]
    multi = "layers" in row
    if (len(layers) != (3 if multi else 1) or len(hashes) != len(layers)
            or multi and (len(row["layers"]) != 3 or "layer_sha256" in row)
            or len({d["digest"] for d in layers}) != len(layers)):
        raise ValueError("Invalid layer list")
    seen = set()
    remaining = 128 * MIB
    for i, desc in enumerate(layers):
        compressed = blob(desc)
        if (desc["mediaType"] != MEDIA or desc["size"] != len(compressed)
                or desc["digest"] != "sha256:" + digest(compressed)):
            raise ValueError("Invalid layer descriptor")
        with gzip.GzipFile(fileobj=io.BytesIO(compressed)) as gz:
            raw = gz.read(remaining + 1)
        remaining -= len(raw)
        if remaining < 0 or hashes[i] != "sha256:" + digest(raw):
            raise ValueError("Invalid layer diff_id or size")
        if multi:
            with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as src:
                entries = list(members(src, seen, NAMES[i]))
            if not entries or row["layers"][i] != dict(
                name=NAMES[i], bytes=len(compressed), sha256=desc["digest"][7:],
                diff_id=hashes[i][7:], blocks_4k=blocks(entries)
            ):
                raise ValueError("Release layer metadata mismatch")
        elif row.get("layer_sha256", desc["digest"][7:]) != desc["digest"][7:]:
            raise ValueError("Legacy layer mismatch")
        yield compressed, raw


def flat_view(manifest, config, row, blob):
    parts = read_layers(manifest, config, row, blob)
    if "layers" not in row:
        return next(parts)[1]
    result = io.BytesIO()
    with tarfile.open(fileobj=result, mode="w", format=tarfile.GNU_FORMAT) as out:
        for _, raw in parts:
            with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as src:
                for member in src:
                    out.addfile(member, src.extractfile(member) if member.isfile() else None)
    return result.getvalue()
