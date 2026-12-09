"""Compile a subscription's used GeoIP categories into rule providers."""

import hashlib
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time

from geodata_domains import MAX_CATEGORY_BYTES, read_bytes, read_varint
from geodata_search import LimitedStream, category_records, decode_rule
from profile_geosite import _source_digest, _stamp
from service_rule_conditions import LOGICAL_TYPES, _clauses


_GEOIP_TYPES = {"GEOIP", "SRC-GEOIP"}
_CATEGORY = re.compile(r"[a-z0-9_-]{1,256}")
_CACHE_VERSION = "v1"


def _selector(value):
    value = value.strip().lower()
    if not _CATEGORY.fullmatch(value):
        raise ValueError(f"Неподдерживаемая категория GeoIP: {value}")
    return value


def _category_streams(stream, wanted, size):
    pending = set(wanted)
    deadline = time.monotonic() + 180
    while pending and stream.tell() < size:
        tag, _ = read_varint(stream)
        length, _ = read_varint(stream)
        start = stream.tell()
        if tag != 10 or not 0 < length <= size - start:
            raise ValueError("Неверная структура списка GeoIP.")
        category = LimitedStream(stream, length, deadline)
        name_tag, _ = read_varint(category)
        name_length, _ = read_varint(category)
        if name_tag != 10 or not 0 < name_length <= min(256, category.remaining):
            raise ValueError("Неверное имя категории GeoIP.")
        name = read_bytes(category, name_length).decode("utf-8").lower()
        if name in pending:
            if length > MAX_CATEGORY_BYTES:
                raise ValueError(f"Категория GeoIP слишком велика: {name}")
            pending.remove(name)
            yield name, category
        stream.seek(start + length)
        # A category may spend most of the export window in the converter.
        deadline = time.monotonic() + 180
    if pending:
        raise ValueError(f"Не найдены категории GeoIP: {', '.join(sorted(pending))}")


def _provider_name(category, digest):
    return "PROFILE-GEOIP-" + hashlib.sha256(f"{digest}:{category}".encode()).hexdigest()[:20]


def _provider(path):
    return {"type": "file", "behavior": "ipcidr", "format": path.suffix[1:], "path": str(path)}


def _cached(directory, name):
    for extension, empty in (("mrs", False), ("text", True)):
        path = directory / f"{name}.{extension}"
        try:
            if path.is_file() and (path.stat().st_size == 0) == empty:
                return _provider(path)
        except FileNotFoundError:
            pass
    return None


def _export(category, directory, name, binary, *, include_ipv6):
    with tempfile.TemporaryDirectory(prefix=".export-", dir=directory) as temporary:
        source = Path(temporary) / f"{name}.text"
        with source.open("w", encoding="ascii", newline="\n") as output:
            for record in category_records(category, allow_reverse=False):
                field, value = decode_rule(record)
                if field == "networks" or field == "ipv6" and include_ipv6:
                    output.write(value + "\n")
                elif field != "ipv6":
                    raise ValueError("В базе GeoIP встретилась запись другого типа.")
        result = source
        if source.stat().st_size:
            result = source.with_suffix(".mrs")
            subprocess.run([os.fspath(binary), "convert-ruleset", "ipcidr", "text", str(source), str(result)],
                           env={**os.environ, "GOGC": "35", "GOMEMLIMIT": "80MiB"},
                           capture_output=True, check=True, timeout=180)
            if not result.is_file() or not result.stat().st_size:
                raise ValueError("Mihomo не смог собрать категорию GeoIP в MRS.")
        # The converter rejects empty sets. An empty IPv4 text provider matches nothing.
        destination = directory / result.name
        result.replace(destination)
        return _provider(destination)


def _providers(selectors, source, directory, binary, *, include_ipv6):
    source = Path(source).absolute()
    stamp = _stamp(source.stat())
    digest = _source_digest(source, stamp)
    cache_version = _CACHE_VERSION + ("-dual-stack" if include_ipv6 else "")
    directory = Path(directory).absolute() / f"{cache_version}-{digest}"
    names = {category: _provider_name(category, digest) for category in selectors}
    providers = {category: _cached(directory, name) for category, name in names.items()}
    if pending := {category for category, provider in providers.items() if provider is None}:
        directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        with source.open("rb") as stream:
            if _stamp(os.fstat(stream.fileno())) != stamp:
                raise OSError("База GeoIP обновилась во время экспорта.")
            for name, category in _category_streams(stream, pending, stamp[2]):
                providers[name] = _export(category, directory, names[name], binary, include_ipv6=include_ipv6)
    return names, providers


def _provider_condition(kind, selector, params, lookup):
    name = lookup(_selector(selector))
    if not name:
        return None
    if kind == "SRC-GEOIP" and "src" not in (part.strip().lower() for part in params):
        params = (*params, "src")
    return name, params


def _rewrite_condition(condition, lookup):
    kind, _, payload = condition.partition(",")
    kind = kind.strip().upper()
    if kind in _GEOIP_TYPES:
        selector, *params = payload.split(",")
        if provider := _provider_condition(kind, selector, params, lookup):
            name, params = provider
            return ",".join(("RULE-SET", name, *params))
    elif kind in LOGICAL_TYPES:
        clauses = _clauses(payload.strip())
        rewritten = [_rewrite_condition(clause, lookup) for clause in clauses]
        if rewritten != clauses:
            return kind + ",(" + ",".join(f"({clause})" for clause in rewritten) + ")"
    return condition


def _rewrite_rule(rule, lookup):
    kind, _, payload = rule.partition(",")
    kind = kind.strip().upper()
    if kind in _GEOIP_TYPES:
        selector, target, *params = payload.split(",")
        if provider := _provider_condition(kind, selector, params, lookup):
            name, params = provider
            return ",".join(("RULE-SET", name, target, *params))
    elif kind in LOGICAL_TYPES:
        conditions, _, target = rule.rpartition(",")
        rewritten = _rewrite_condition(conditions, lookup)
        if rewritten != conditions:
            return rewritten + "," + target
    return rule


def compile_geoip(rules, *, source, directory, binary, include_ipv6=False):
    """Return rules and local providers while preserving match order and flags."""
    selectors = set()
    rules = list(rules)
    for rule in rules:
        _rewrite_rule(rule, selectors.add)
    if not selectors:
        return rules, {}
    names, providers = _providers(selectors, source, directory, binary, include_ipv6=include_ipv6)
    return ([_rewrite_rule(rule, names.get) for rule in rules],
            {name: providers[category] for category, name in names.items()})
