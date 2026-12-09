"""Shared DNS group settings and domain selection."""

import re


def groups_from_servers(rows, *, sort_scopes=True):
    groups = [{
        "id": row["id"], "name": row["name"], "mode": "serial", "addresses": [row["address"]],
        "zones": list(row.get("zones", ())), "route": row.get("route") or "SELECTOR",
        "enabled": row["enabled"], "fake_ip": None,
    } for row in rows]
    return (sorted(groups, key=lambda group: max(map(len, group["zones"]), default=0), reverse=True)
            if sort_scopes else groups)


def servers_from_groups(groups):
    """Compatibility view for bootstrapping, labels and existing route bindings."""
    for group in groups:
        for index, address in enumerate(group["addresses"], 1):
            yield {
                "id": f'{group["id"]}-{index}', "name": group["name"], "address": address,
                "zones": group["zones"], "route": group["route"], "enabled": group["enabled"],
            }


def parse_groups(groups, *, address_check, route_check, zone_check):
    if not isinstance(groups, list) or len(groups) > 200:
        raise ValueError("Допустимо до 200 групп DNS.")
    result = []
    seen = set()
    for group in groups:
        if not isinstance(group, dict):
            raise ValueError("Некорректная группа DNS.")
        ident, name, mode, route = (group.get(field) for field in ("id", "name", "mode", "route"))
        addresses = group.get("addresses")
        enabled, fake_ip = group.get("enabled"), group.get("fake_ip")
        if (not isinstance(ident, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,80}", ident) or ident in seen
                or not isinstance(name, str) or not 1 <= len(name.strip()) <= 100
                or any(ord(char) < 32 or ord(char) == 127 for char in name)
                or mode not in ("serial", "parallel") or not isinstance(route, str)
                or type(enabled) is not bool or (fake_ip is not None and type(fake_ip) is not bool)):
            raise ValueError("Проверьте название, маршрут и режим группы DNS.")
        if not isinstance(addresses, list) or not 1 <= len(addresses) <= 32:
            raise ValueError("Укажите от 1 до 32 адресов в группе DNS.")
        if any(not isinstance(address, str) or not address.strip() for address in addresses):
            raise ValueError("Укажите адреса DNS-серверов.")
        addresses = list(dict.fromkeys(address.strip() for address in addresses))
        route_check(route)
        for address in addresses:
            address_check(address)
        zones = zone_check(group.get("zones", []))
        seen.add(ident)
        result.append({"id": ident, "name": name.strip(), "mode": mode, "addresses": addresses,
                       "zones": zones, "route": route, "enabled": enabled, "fake_ip": fake_ip})
    return result


def draft_groups(groups):
    """Keep unfinished text without accepting unbounded or structurally invalid input."""
    if not isinstance(groups, list) or len(groups) > 200:
        raise ValueError("Допустимо до 200 групп DNS.")
    for group in groups:
        if not isinstance(group, dict) or type(group.get("enabled")) is not bool:
            raise ValueError("Некорректная группа DNS.")
        if any(not isinstance(group.get(key), str) or len(group[key]) > 2048
               for key in ("id", "name", "mode", "route")):
            raise ValueError("Некорректная группа DNS.")
        if group.get("fake_ip") is not None and type(group.get("fake_ip")) is not bool:
            raise ValueError("Некорректный режим FakeIP.")
        for key, maximum, width in (("addresses", 32, 2048), ("zones", 64, 253)):
            values = group.get(key, [])
            if (not isinstance(values, list) or len(values) > maximum
                    or any(not isinstance(value, str) or len(value) > width for value in values)):
                raise ValueError("Некорректные адреса или зоны DNS.")
            group.setdefault(key, [])
    return groups


def selector(zone):
    """Return a Mihomo matcher and a suffix/exact/GeoSite value."""
    if zone.startswith("geosite:"):
        return "GEOSITE", zone[len("geosite:"):]
    if zone.startswith("full:"):
        return "DOMAIN", zone[len("full:"):]
    return "DOMAIN-SUFFIX", zone.removeprefix("+.").removeprefix(".")


def matching_groups(groups, name, geosite_match=None):
    name = name.rstrip(".").lower()

    def matches(zone):
        kind, value = selector(zone)
        if kind == "DOMAIN":
            return name == value
        if kind == "DOMAIN-SUFFIX":
            return name == value or name.endswith("." + value)
        return bool(geosite_match and geosite_match(value, name))

    return [group for group in groups if group["enabled"] and
            (not group["zones"] or any(map(matches, group["zones"])))]


def fake_ip_policy(groups, default):
    """Describe the first applicable group's requested address mode."""
    scoped, catch_all = {}, None
    for group in groups:
        if not group["enabled"]:
            continue
        value = group.get("fake_ip")
        value = default if value is None else value
        if not group["zones"]:
            catch_all = value
            break
        for zone in group["zones"]:
            scoped.setdefault(selector(zone), value)
    return [(kind, value, fake_ip) for (kind, value), fake_ip in scoped.items()], default if catch_all is None else catch_all
