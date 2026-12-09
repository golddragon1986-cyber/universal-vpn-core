"""Mihomo routing conditions shared by native and subscription rules."""

import ipaddress
import re


LOGICAL_TYPES = frozenset({"AND", "OR", "NOT"})
MATCH_TYPES = frozenset({
    "DOMAIN", "DOMAIN-SUFFIX", "DOMAIN-KEYWORD", "DOMAIN-REGEX", "GEOSITE",
    "GEOIP", "SRC-GEOIP", "IP-CIDR", "IP-CIDR6", "SRC-IP-CIDR", "NETWORK",
    "DST-PORT", "SRC-PORT", "PROTOCOL",
})
MAX_DEPTH = 12
MAX_LENGTH = 4096
_NO_RESOLVE = ",no-resolve"
_CONTROL = re.compile(r"[\x00-\x1f\x7f]")
_INVALID = "Проверьте формат условия Mihomo."
_PARENTHESES = "Проверьте скобки в условии Mihomo."


def _clauses(value):
    if not value.startswith("(") or not value.endswith(")"):
        raise ValueError(_PARENTHESES)
    inner = value[1:-1]
    parts = []
    depth, start = 0, 0
    for index, char in enumerate(inner):
        if char == "(":
            depth += 1
        elif char == ")":
            depth -= 1
            if depth < 0:
                raise ValueError(_PARENTHESES)
        elif char == "," and depth == 0:
            parts.append(inner[start:index].strip())
            start = index + 1
    parts.append(inner[start:].strip())
    if depth or any(not part.startswith("(") or not part.endswith(")") for part in parts):
        raise ValueError(_PARENTHESES)
    return [part[1:-1].lstrip() for part in parts]


def _check_arity(kind, children):
    if (kind == "NOT" and len(children) != 1) or (kind != "NOT" and len(children) < 2):
        raise ValueError("Проверьте количество условий в правиле Mihomo.")


def _leaf(kind, value, no_resolve, depth):
    if (kind not in MATCH_TYPES or not isinstance(value, str) or not value.strip()
            or "," in value or _CONTROL.search(value) or type(no_resolve) is not bool):
        raise ValueError("Условие этого типа не поддерживается.")
    if kind == "PROTOCOL" and (depth or value != "bittorrent" or no_resolve):
        raise ValueError("BitTorrent можно использовать только как отдельное условие.")
    return {"kind": kind, "value": value, "no_resolve": no_resolve}


def _parse(text, depth):
    kind, separator, value = text.partition(",")
    if not separator or depth > MAX_DEPTH:
        raise ValueError(_INVALID)
    if kind in LOGICAL_TYPES:
        children = _clauses(value.rstrip())
        _check_arity(kind, children)
        return {"kind": kind, "children": [_parse(child, depth + 1) for child in children]}
    trimmed = value.rstrip()
    no_resolve = trimmed.endswith(_NO_RESOLVE)
    if no_resolve:
        value = trimmed.removesuffix(_NO_RESOLVE)
    return _leaf(kind, value, no_resolve, depth)


def parse(text, *, limit=MAX_LENGTH):
    """Parse a condition without a routing target."""
    if not isinstance(text, str) or (limit is not None and len(text) > limit) or _CONTROL.search(text):
        raise ValueError(_INVALID)
    return _parse(text.lstrip(), 0)


def _render(tree, depth):
    if not isinstance(tree, dict) or not isinstance(kind := tree.get("kind"), str) or depth > MAX_DEPTH:
        raise ValueError(_INVALID)
    if kind in LOGICAL_TYPES:
        children = tree.get("children")
        if tree.keys() != {"kind", "children"} or not isinstance(children, list):
            raise ValueError(_INVALID)
        _check_arity(kind, children)
        clauses = ",".join(f"({_render(child, depth + 1)})" for child in children)
        return f"{kind},({clauses})"
    if tree.keys() != {"kind", "value", "no_resolve"}:
        raise ValueError(_INVALID)
    leaf = _leaf(kind, tree["value"], tree["no_resolve"], depth)
    return f"{kind},{leaf['value']}" + (_NO_RESOLVE if leaf["no_resolve"] else "")


def expression(tree, *, limit=MAX_LENGTH):
    """Validate a condition tree and serialize it without a routing target."""
    text = _render(tree, 0)
    # A standalone regular expression may contain parentheses that the logic parser
    # cannot distinguish from delimiters when the same expression is nested.
    if parse(text, limit=limit) != tree:
        raise ValueError(_PARENTHESES)
    return text


def leaves(tree):
    """Yield the leaves of a validated condition tree in order."""
    if tree["kind"] in LOGICAL_TYPES:
        for child in tree["children"]:
            yield from leaves(child)
    else:
        yield tree


def validate_native(tree):
    import ipaddress

    expression(tree)
    for leaf in leaves(tree):
        kind, value = leaf["kind"], leaf["value"]
        if leaf["no_resolve"] and kind not in {"GEOIP", "IP-CIDR", "IP-CIDR6"}:
            raise ValueError("Укажите no-resolve только для проверки IP назначения.")
        if kind in {"IP-CIDR", "IP-CIDR6", "SRC-IP-CIDR"}:
            try:
                if "/" not in value:
                    raise ValueError
                ipaddress.ip_network(value, strict=False)
            except ValueError:
                raise ValueError("Укажите IP-сеть и длину префикса.") from None
        elif kind in {"GEOIP", "SRC-GEOIP", "GEOSITE"}:
            if not re.fullmatch(r"[A-Za-z0-9_.@!~\-]+", value):
                raise ValueError("Укажите категорию GeoDAT.")
        elif kind in {"DST-PORT", "SRC-PORT"}:
            for part in value.split("/"):
                if (not (bounds := re.fullmatch(r"([0-9]{1,5})(?:-([0-9]{1,5}))?", part))
                        or not 1 <= int(bounds[1]) <= int(bounds[2] or bounds[1]) <= 65535):
                    raise ValueError("Укажите порты от 1 до 65535.")
        elif kind == "NETWORK" and value not in {"tcp", "udp"}:
            raise ValueError("Выберите TCP или UDP.")


def route_expression(tree, target):
    match = expression(tree)
    if match.endswith(_NO_RESOLVE):
        return match.removesuffix(_NO_RESOLVE) + "," + target + _NO_RESOLVE
    return match + "," + target


def available(tree):
    if tree.get("kind") != "PROTOCOL":
        return True
    from vpn_profile_runtime import _use_bittorrent

    return _use_bittorrent({"bittorrent_positions": [0]})


def applied_conditions(settings=None, items=None):
    from quick_scenarios import service_rows
    from routing_panel import read_settings
    from service_routes_panel import read_services

    if settings is None:
        settings = read_settings()
    if not settings.get("services_enabled", True):
        return []
    if items is None:
        try:
            items = read_services()
        except FileNotFoundError:
            return []
    return [item for item in service_rows(items, settings) if item.get("enabled", True)
            and (tree := item.get("conditions")) and available(tree)]


def capture_conditions(settings=None, items=None):
    return any(item.get("target") != "PASS" for item in applied_conditions(settings, items))


DOMAIN_KINDS = frozenset({"DOMAIN", "DOMAIN-SUFFIX", "DOMAIN-SUFFIX-ONLY", "DOMAIN-KEYWORD", "DOMAIN-REGEX"})
NETWORK_KINDS = frozenset({"IP-CIDR", "IP-CIDR6", "SRC-IP-CIDR"})


def domain_suffixes(name):
    return {name[index + 1:] for index, character in enumerate(name) if character == "."} | {name}


def domain_matches(kind, value, name, suffixes):
    if kind == "DOMAIN-REGEX":
        try:
            return bool(re.search(value, name))
        except re.error:
            return False
    value = value.lower().rstrip(".")
    if kind == "DOMAIN-SUFFIX":
        return value in suffixes
    if kind == "DOMAIN-SUFFIX-ONLY":
        return name != value and value in suffixes
    if kind == "DOMAIN-KEYWORD":
        return value in name
    return kind == "DOMAIN" and value == name


def condition_matches_query(tree, query, *, network=None):
    """Search condition fields without evaluating the rule against a packet."""
    if not tree:
        return False
    if network is not None:
        for field in leaves(tree):
            if field["kind"] not in NETWORK_KINDS:
                continue
            try:
                candidate = ipaddress.ip_network(field["value"], strict=False)
            except ValueError:
                continue
            if candidate.version == network.version and candidate.overlaps(network):
                return True
        return False
    suffixes = domain_suffixes(query)
    return any(query in field["value"].casefold()
               or domain_matches(field["kind"], field["value"], query, suffixes)
               for field in leaves(tree))


def condition_matches_domain(tree, name, suffixes):
    """Return None when the domain alone cannot establish the match."""
    kind = tree["kind"]
    if kind in DOMAIN_KINDS:
        return domain_matches(kind, tree["value"], name, suffixes)
    if kind not in LOGICAL_TYPES:
        return None
    results = [condition_matches_domain(child, name, suffixes) for child in tree["children"]]
    if kind == "AND":
        if False in results:
            return False
        return None if None in results else True
    if kind == "OR":
        if True in results:
            return True
        return None if None in results else False
    result = results[0]
    return None if result is None else not result
