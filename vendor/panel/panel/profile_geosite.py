"""Export the GeoSite categories used by subscriptions as local Mihomo rule sets."""

from contextlib import ExitStack
from functools import lru_cache
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

from geodata_domains import MAX_CATEGORY_BYTES, fields, read_bytes, read_varint


CACHE_VERSION = "v1"
FORMATS = {"domain": "mrs", "classical": "text"}


def _selector(value):
    category, *attributes = (part.strip().lower() for part in value.split("@"))
    if not category or category.startswith("!") or len(category.encode("utf-8")) > 256:
        raise ValueError(f"Invalid GeoSite category: {value}")
    return category, frozenset(filter(None, attributes))


def _stamp(info):
    return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns


@lru_cache(maxsize=8)
def _source_digest(path, stamp):
    with path.open("rb") as stream:
        if _stamp(os.fstat(stream.fileno())) != stamp:
            raise OSError("GeoSite data changed during export")
        return hashlib.file_digest(stream, "sha256").hexdigest()


def _category_payloads(stream, wanted, size):
    """Scan once and read the payloads only for requested categories."""
    missing = set(wanted)
    while missing and stream.tell() < size:
        tag, _ = read_varint(stream)
        length, _ = read_varint(stream)
        start = stream.tell()
        if tag != 10 or not 0 < length <= size - start:
            raise ValueError("Invalid GeoSite list entry")
        name_tag, _ = read_varint(stream)
        name_length, _ = read_varint(stream)
        if name_tag != 10 or not 0 < name_length <= min(256, start + length - stream.tell()):
            raise ValueError("Invalid GeoSite category name")
        name = read_bytes(stream, name_length).decode("utf-8").lower()
        if name in missing:
            if length > MAX_CATEGORY_BYTES:
                raise ValueError(f"GeoSite category is too large: {name}")
            missing.remove(name)
            yield name, read_bytes(stream, start + length - stream.tell())
        stream.seek(start + length)
    if missing:
        raise ValueError(f"GeoSite categories are missing: {', '.join(sorted(missing))}")


def _domain(record, read_attributes):
    kind, value = 0, None
    attributes = set()
    for field, raw in fields(record):
        if field == 1:
            kind = raw
        elif field == 2:
            value = raw.decode("utf-8")
        elif field == 3 and read_attributes:
            # Mihomo's boolean selector tests attribute key presence.
            attributes.update(item.decode("utf-8").lower() for tag, item in fields(raw) if tag == 1)
    if kind not in range(4) or not value:
        raise ValueError("Invalid GeoSite domain record")
    return kind, value, attributes


def _rule(kind, value):
    if kind >= 2:
        if (value != value.strip() or value.startswith(("#", "//"))
                or any(char in value for char in "\r\n/")):
            raise ValueError("GeoSite domain cannot be represented as MRS text")
        return "domain", ("+." if kind == 2 else "") + value
    if (kind == 0 and value == value.lower() and value == value.strip()
            and all(char not in value for char in ",\r\n")):
        return "classical", "DOMAIN-KEYWORD," + value
    if kind == 0:
        value = re.sub(r"([.\\+*?\[\]^$(){}|])", r"\\\1", value)
    # DOMAIN-REGEX enables ignore-case by default, while GeoSite regex does not.
    # Escaping whitespace keeps the classical parser from trimming it around commas.
    pattern = "".join(fr"\u{ord(char):04x}" if char.isspace() else char for char in value)
    return "classical", fr"DOMAIN-REGEX,(?!\A\z)(?-i:{pattern})"


def _provider_name(category, attributes):
    key = "@".join((category, *sorted(attributes))).encode("utf-8")
    return "PROFILE-GEOSITE-" + hashlib.sha256(key).hexdigest()[:20]


def _providers(directory, name, formats):
    return {
        f"{name}-{behavior}": {"type": "file", "behavior": behavior, "format": FORMATS[behavior],
                               "path": str(directory / f"{name}-{behavior}.{FORMATS[behavior]}")}
        for behavior in formats
    }


def _cached(directory, name):
    try:
        formats = json.loads((directory / f"{name}.json").read_bytes())
        if formats not in (["domain"], ["classical"], ["domain", "classical"]):
            return None
        providers = _providers(directory, name, formats)
        if all(Path(row["path"]).is_file() and (row["format"] != "mrs" or Path(row["path"]).stat().st_size)
               for row in providers.values()):
            return providers
    except (FileNotFoundError, UnicodeError, ValueError):
        pass
    return None


def _compile_directory(directory, binary, category, payload, variants):
    with tempfile.TemporaryDirectory(prefix=".export-", dir=directory) as temporary:
        stage = Path(temporary)
        files = {attrs: {} for attrs in variants}
        read_attributes = any(variants)
        with ExitStack() as stack:
            for field, record in fields(payload):
                if field != 2:
                    continue
                kind, value, attributes = _domain(record, read_attributes)
                for attrs, handles in files.items():
                    if not attrs <= attributes:
                        continue
                    behavior, rule = _rule(kind, value)
                    if behavior not in handles:
                        path = stage / f"{variants[attrs]}-{behavior}.text"
                        handles[behavior] = stack.enter_context(path.open("w", encoding="utf-8", newline="\n"))
                    handles[behavior].write(rule + "\n")
        for attrs, name in variants.items():
            formats = [kind for kind in FORMATS if kind in files[attrs]] or ["classical"]
            providers = _providers(directory, name, formats)
            for behavior, row in zip(formats, providers.values()):
                path = stage / f"{name}-{behavior}.text"
                if behavior == "domain":
                    path, input_path = path.with_suffix(".mrs"), path
                    subprocess.run(
                        [os.fspath(binary), "convert-ruleset", "domain", "text", str(input_path), str(path)],
                        env={**os.environ, "GOGC": "35", "GOMEMLIMIT": "80MiB"},
                        capture_output=True, check=True, timeout=60,
                    )
                    if not path.stat().st_size:
                        raise ValueError(f"Mihomo generated an empty MRS for {category}")
                elif not path.exists():
                    # A valid attribute filter with no matching entries must match nothing.
                    path.touch()
                path.replace(row["path"])
            manifest = stage / f"{name}.json"
            manifest.write_text(json.dumps(formats), encoding="utf-8")
            manifest.replace(directory / manifest.name)


def export(categories, *, source, directory, binary="mihomo"):
    """Return one or two local provider specs per requested positive category."""
    requested = {value: _selector(value) for value in categories}
    if not requested:
        return {}
    source = Path(source).absolute()
    stamp = _stamp(source.stat())
    directory = Path(directory).absolute() / f"{CACHE_VERSION}-{_source_digest(source, stamp)}"
    names = {selection: _provider_name(*selection) for selection in requested.values()}
    cached = {selection: _cached(directory, name) for selection, name in names.items()}
    pending = {}
    for (category, attrs), name in names.items():
        if cached[category, attrs] is None:
            pending.setdefault(category, {})[attrs] = name
    if pending:
        directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        with source.open("rb") as stream:
            if _stamp(os.fstat(stream.fileno())) != stamp:
                raise OSError("GeoSite data changed during export")
            for category, payload in _category_payloads(stream, pending, stamp[2]):
                _compile_directory(directory, binary, category, payload, pending[category])
        for category, variants in pending.items():
            for attrs, name in variants.items():
                cached[category, attrs] = _cached(directory, name)
    return {value: cached[selection] for value, selection in requested.items()}
