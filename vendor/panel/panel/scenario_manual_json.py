"""Serialize and stage the editable configuration of an ordinary routing scenario."""

import hashlib
import json
import re
import uuid

import service_routes_panel as service
from quick_scenarios import (
    FALLBACK_ROUTES, PRESETS, pending_exception_rules, profile, scenario_kind, scenario_owner,
    scenario_sources, source_key,
)


INVALID = "Проверьте структуру JSON сценария."
STALE = "Сценарий изменился. Откройте редактор заново."
BAD_RULE = "Проверьте настройки правила сценария."
BAD_REF = "Источник или категория GeoDAT недоступны."
RULE_DEFAULTS = {
    **{field: [] for field in service.GEO_INLINE_FIELDS},
    "conditions": None,
    "port_matches": [],
    "target": "SELECTOR",
    "dns_answer": "auto",
    "enabled": True,
    "routeros_export": None,
    "geo_sources": [],
}
GEO_DEFAULTS = {"included": [], "excluded": [], "names": {}, "sources": {}, "route": None}
PROFILE_FIELDS = {"base", "name", "fallback", "dns", "geodata", "removed_rules"}


def _canonical(value):
    return json.dumps(value, ensure_ascii=True, sort_keys=True, separators=(",", ":"), allow_nan=False)


def _shape(value, fields, required=(), *, message=INVALID):
    if not isinstance(value, dict) or set(value) - fields or set(required) - set(value):
        raise ValueError(message)


def _string(value, maximum, message=INVALID):
    if (not isinstance(value, str) or not 1 <= len(value.strip()) <= maximum
            or any(ord(char) < 32 or ord(char) == 127 or 0xD800 <= ord(char) <= 0xDFFF for char in value)):
        raise ValueError(message)
    return value.strip()


def _refs(row):
    return [
        {"id": ref["id"], "category": ref["category"], "file_based": bool(ref.get("file_based")),
         "whole_file": ref["category"] == "*"}
        for ref in service.geo_sources(row)
    ]


def _rule_document(row, ident):
    inline = {field: set(entries) for field, entries in service.geo_inline_rules(row).items()}
    return {
        "id": ident,
        "name": row["name"],
        **{field: row.get(field, default) for field, default in RULE_DEFAULTS.items()},
        **{field: [entry for entry in row.get(field, ()) if entry not in inline.get(field, ())]
           for field in service.GEO_INLINE_FIELDS},
        "geo_sources": _refs(row),
    }


def _scoped_rows(key, settings, items, sources):
    scoped = [
        row for row in items if scenario_owner(row) == key and (
            row.get("scenario_custom") or row.get("scenario_rule", row["name"].casefold()) != "blocked-from-ru-ip"
        )
    ]
    return scoped + pending_exception_rules(key, items, sources, settings)


def _snapshot(key, settings, items, sources):
    values = profile(settings, key)
    geo = values.get("geodata") or {}
    dns = values.get("dns")
    if dns and dns.get("version") != 3:
        from dns_panel import normalize

        normalized = normalize(dns)
        dns_view = {"fake_ip": normalized["fake_ip"], "groups": normalized["groups"]}
    else:
        dns_view = {"fake_ip": dns.get("fake_ip", False), "groups": dns["groups"]} if dns else None
    rows = {
        row.get("id") or f"legacy:{position}": row
        for position, row in enumerate(_scoped_rows(key, settings, items, sources))
    }
    doc = {
        "id": key,
        "profile": {
            "base": scenario_kind(settings, key),
            "name": values.get("name"),
            "fallback": values.get("fallback"),
            "dns": dns_view,
            "geodata": {field: geo.get(field, default) for field, default in GEO_DEFAULTS.items()},
            "removed_rules": values.get("removed_rules", []),
        },
        "rules": [_rule_document(row, ident) for ident, row in rows.items()],
    }
    doc["revision"] = hashlib.sha256(_canonical(doc).encode("ascii")).hexdigest()
    return doc, rows


def document(key, settings, items, sources):
    return _snapshot(key, settings, items, sources)[0]


def _string_list(values, check, message=INVALID):
    if not isinstance(values, list):
        raise ValueError(message)
    return list(dict.fromkeys(check(value) for value in values))


def _dns(value):
    from dns_panel import parse_settings, persistable

    _shape(value, {"fake_ip", "groups"}, {"fake_ip", "groups"})
    if type(value["fake_ip"]) is not bool or not isinstance(value["groups"], list):
        raise ValueError(INVALID)
    fields = {"id", "name", "mode", "addresses", "zones", "route", "enabled", "fake_ip"}
    for group in value["groups"]:
        _shape(group, fields)
    return persistable(parse_settings({"fake_ip": ["1" if value["fake_ip"] else "0"],
                                      "groups": [_canonical(value["groups"])]}))


def _known_source(value, choices, previous=()):
    if not isinstance(value, str) or (value not in choices and value not in previous):
        raise ValueError(BAD_REF)
    return value


def _geodata(value, old, kind, sources):
    from geodata_transport import validate

    _shape(value, set(GEO_DEFAULTS), GEO_DEFAULTS)
    choices = {"catalog-index", *sources, *(source_key(kind, sid, sources) for sid in sources)}
    value["included"] = _string_list(
        value["included"], lambda ref: _known_source(ref, {"catalog-index", *sources}, old["included"]), BAD_REF
    )
    value["excluded"] = _string_list(
        value["excluded"], lambda ref: _known_source(ref, choices, old["excluded"]), BAD_REF
    )
    if set(value["excluded"]) & {source_key(kind, sid, sources) for sid in value["included"]}:
        raise ValueError(BAD_REF)
    for field in ("names", "sources"):
        if not isinstance(value[field], dict):
            raise ValueError(INVALID)
        for ref, setting in value[field].items():
            _known_source(ref, choices, old[field])
            if old[field].get(ref) != setting:
                setting = _string(setting, 100)
                value[field][ref] = validate(setting) if field == "sources" else setting
    if value["route"] is not None and value["route"] != old["route"]:
        value["route"] = validate(_string(value["route"], 100))
    return {field: setting for field, setting in value.items() if setting}


def _apply_profile(values, new, old, sources):
    _shape(new, PROFILE_FIELDS, PROFILE_FIELDS)
    if new["base"] != old["base"]:
        raise ValueError(INVALID)
    for field in PROFILE_FIELDS - {"base"}:
        current = new[field]
        if _canonical(current) == _canonical(old[field]):
            continue
        if field == "geodata":
            current = _geodata(current, old[field], old["base"], sources)
            current = {**{k: v for k, v in (values.get("geodata") or {}).items() if k not in GEO_DEFAULTS},
                       **current}
        elif field == "fallback" and current is not None and current not in FALLBACK_ROUTES:
            raise ValueError("Недопустимая группа маршрутизации")
        elif field == "name" and current is not None:
            current = _string(current, 100, "Укажите название сценария до 100 символов.")
        elif field == "dns" and current is not None:
            current = _dns(current)
        elif field == "removed_rules":
            current = _string_list(current, lambda name: _string(name, 100))
        if current:
            values[field] = current
        else:
            values.pop(field, None)


def _domains(values, field):
    from router_routes import validate_destination

    def check(value):
        if field == "regex_domains":
            return _string(value, 1024, BAD_RULE)
        value = _string(value, 253, BAD_RULE).lower().rstrip(".")
        if field == "networks":
            return validate_destination(value + "/32" if re.fullmatch(r"[0-9]+(?:\.[0-9]+){3}", value) else value)
        if field == "keyword_domains" and re.fullmatch(r"[a-z0-9.-]{1,253}", value):
            return value
        if field != "keyword_domains" and service.DOMAIN_RE.fullmatch(value):
            return value
        raise ValueError(BAD_RULE)

    return _string_list(values, check, BAD_RULE)


def _ports(matches):
    from service_port_rules import parse_port_matches

    if not isinstance(matches, list):
        raise ValueError(BAD_RULE)
    for match in matches:
        _shape(match, {"protocol", "ports"}, {"protocol", "ports"}, message=BAD_RULE)
    return parse_port_matches([row["protocol"] for row in matches], [row["ports"] for row in matches])


def _rule_refs(refs, sources, *, deferred):
    if not isinstance(refs, list):
        raise ValueError(BAD_REF)
    result, seen = [], set()
    for ref in refs:
        fields = {"id", "category", "file_based", "whole_file"}
        _shape(ref, fields, {"id", "category"}, message=BAD_REF)
        sid = _known_source(ref["id"], {*sources, "meta:geosite", "meta:geoip"})
        category = ref["category"]
        row = sources.get(sid, {})
        if (not isinstance(category, str) or not re.fullmatch(r"\*|[A-Za-z0-9_.@!~\-]{1,253}", category)
                or (sid.startswith("meta:") and category == "*")
                or (sid.startswith("preset-source:") and not deferred)
                or (not sid.startswith("meta:") and not (row.get("file") or row.get("url")))
                or (not sid.startswith("meta:") and category != "*" and row.get("kind") != "geodat")
                or type(ref.get("file_based", False)) is not bool
                or ("whole_file" in ref and ref["whole_file"] is not (category == "*"))
                or (sid, category.casefold()) in seen):
            raise ValueError(BAD_REF)
        seen.add((sid, category.casefold()))
        result.append({"id": sid, "category": category, "file_based": ref.get("file_based", False),
                       "whole_file": category == "*", "user_selected": True})
    return result


def _updated_rule(rule, previous, old, key, settings, sources, report, created):
    from service_network_policy import require_rule_target, set_routeros_export
    from service_rule_conditions import validate_native

    _shape(rule, {"id", "name", *RULE_DEFAULTS}, {"name"}, message=BAD_RULE)
    old_values = old or {**RULE_DEFAULTS, "routeros_export": False}
    values = {**old_values, **rule}
    entry = dict(previous)
    if old is None:
        entry.update(id=uuid.uuid4().hex, quick_scenario=key, scenario_custom=True)
    elif not entry.get("quick_scenario"):
        entry.update(quick_scenario=key, scenario_rule=entry["name"].casefold())
    entry["name"] = _string(values["name"], 100, BAD_RULE)
    target = values["target"]
    if (not isinstance(target, str) or (target != previous.get("target", "SELECTOR")
            and target not in service.ROUTE_LABELS and target not in service.route_targets())):
        raise ValueError("Недопустимая группа маршрутизации")
    entry["target"] = target
    if type(values["enabled"]) is not bool or values["dns_answer"] not in ("auto", "fake-ip", "real-ip"):
        raise ValueError(BAD_RULE)
    entry.update(enabled=values["enabled"], dns_answer=values["dns_answer"])
    conditions = values["conditions"]
    if conditions is not None:
        validate_native(conditions)
        entry["conditions"] = conditions
    else:
        entry.pop("conditions", None)
    if values["port_matches"] != old_values["port_matches"]:
        entry["port_matches"] = _ports(values["port_matches"])
    if entry.get("port_matches") and conditions is not None and any(
            values[field] != old_values[field] for field in ("conditions", "port_matches")):
        raise ValueError(BAD_RULE)
    if not entry.get("port_matches"):
        entry.pop("port_matches", None)
    inline = service.geo_inline_rules(entry)
    for field in service.GEO_INLINE_FIELDS:
        if values[field] != old_values[field]:
            manual = _domains(values[field], field)
            generated = set(inline.get(field, ()))
            retained = [value for value in entry.get(field, ()) if value in generated]
            entry[field] = list(dict.fromkeys([*manual, *retained]))
    if values["geo_sources"] != old_values["geo_sources"]:
        deferred = bool(entry.get("scenario_deferred"))
        refs = _rule_refs(values["geo_sources"], sources, deferred=deferred)
        if deferred and refs:
            entry["geo_sources"] = refs
        else:
            service.append_geo_sources(entry, refs, report, created, replace=True)
            entry.pop("scenario_deferred", None)
            if not entry.get("scenario_custom"):
                entry["scenario_geo_configured"] = True
    if not service.service_rule_count(entry) and not (entry.get("scenario_deferred") and service.geo_sources(entry)):
        raise ValueError("Добавьте домен, IPv4-сеть, файл или категорию GeoDAT либо протокол и порты.")
    require_rule_target(entry, settings["main_proxy"])
    export = values["routeros_export"]
    if export is not None and type(export) is not bool:
        raise ValueError(BAD_RULE)
    if export is None:
        entry.pop("routeros_export", None)
    elif old is None or export != old["routeros_export"] or (
            export and any(values[field] != old[field] for field in ("conditions", "networks", "port_matches", "geo_sources", "target"))):
        set_routeros_export(entry, "1" if export else "0")
    return entry


def save(key, raw, settings, *, report=lambda _stage: None):
    from geodata_panel import entries
    from geodata_service_files import remove_providers
    from routing_panel import write_settings
    from scenario_json_ui import parse_document

    incoming = parse_document(raw)
    _shape(incoming, {"id", "revision", "profile", "rules"}, {"id", "revision", "profile", "rules"})
    if incoming["id"] != key:
        raise ValueError(INVALID)
    items = service.read_services()
    catalog = entries()
    current, existing = _snapshot(key, settings, items, catalog)
    if incoming["revision"] != current["revision"]:
        raise ValueError(STALE)
    if _canonical(incoming) == _canonical(current):
        return "Настройки сценария сохранены в черновик."
    kind = current["profile"]["base"]
    sources = scenario_sources(kind, catalog)
    values = dict(profile(settings, key))
    _apply_profile(values, incoming["profile"], current["profile"], sources)
    requested = incoming["rules"]
    if not isinstance(requested, list):
        raise ValueError(INVALID)
    rows = []
    seen = set()
    persisted = {id(row) for row in items}
    baseline = {row["id"]: row for row in current["rules"]}
    created = []
    try:
        for change in requested:
            _shape(change, {"id", "name", *RULE_DEFAULTS}, {"name"}, message=BAD_RULE)
            ident = change.get("id")
            if ident is not None:
                if not isinstance(ident, str) or ident in seen or ident not in existing:
                    raise ValueError(BAD_RULE)
                seen.add(ident)
            row = existing.get(ident, {})
            if _canonical(change) != _canonical(baseline.get(ident)):
                row = _updated_rule(change, row, baseline.get(ident), key, settings, sources, report, created)
            rows.append(row)
        removed = set(values.get("removed_rules", ()))
        for ident, row in existing.items():
            if ident not in seen and not row.get("scenario_custom"):
                removed.add(row.get("scenario_rule", row["name"].casefold()))
        if removed:
            values["removed_rules"] = sorted(removed)
        if any(not row.get("scenario_custom")
               and row.get("scenario_rule", row["name"].casefold()) in removed for row in rows):
            raise ValueError(BAD_RULE)
        geo = values.get("geodata") or {}
        excluded = set(geo.get("excluded", ()))
        if any(ref["id"] in excluded or source_key(kind, ref["id"], sources) in excluded
               for row in rows for ref in service.geo_sources(row)):
            raise ValueError(BAD_REF)

        scoped = {id(row) for row in existing.values()} & persisted
        if _canonical(requested) != _canonical(current["rules"]):
            replacements = iter(rows)
            updated = []
            for row in items:
                if id(row) in scoped:
                    replacement = next(replacements, None)
                    if replacement is not None:
                        updated.append(replacement)
                else:
                    updated.append(row)
            updated.extend(replacements)
            providers = {name for row in updated for name in row.get("geo_sets", ())}
            obsolete = {name for row in items for name in row.get("geo_sets", ())} - providers
            # Assign IDs only to the scoped rows. Legacy shared and other scenarios are untouched.
            service.ensure_service_ids(rows)
            service.write_services(updated, assign_ids=False)
            remove_providers(obsolete)
        profiles = settings.setdefault("scenario_profiles", {})
        if values or key not in PRESETS:
            profiles[key] = values
        else:
            profiles.pop(key, None)
        if not profiles:
            settings.pop("scenario_profiles", None)
        write_settings(settings)
    except Exception:
        remove_providers(created)
        raise
    return "Настройки сценария сохранены в черновик."
