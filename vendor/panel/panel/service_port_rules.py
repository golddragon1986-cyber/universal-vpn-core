"""Destination TCP and UDP port conditions for service rules."""

import re


_PORT_RANGE = re.compile(r"([0-9]{1,5})(?:-([0-9]{1,5}))?")
_PAIR_ERROR = "Укажите протокол TCP или UDP и порты для каждой строки."
_PORT_ERROR = "Укажите порты от 1 до 65535. Диапазон задаётся через дефис."


def _match(protocol, ports):
    if protocol not in ("tcp", "udp") or not isinstance(ports, str) or not ports.strip():
        raise ValueError(_PAIR_ERROR)

    normalized = []
    ports = re.sub(r"\s*[-–—]\s*", "-", ports).strip(" ,;\t\r\n")
    for token in re.split(r"[,;\s]+", ports):
        bounds = _PORT_RANGE.fullmatch(token)
        if not bounds:
            raise ValueError(_PORT_ERROR)
        first = int(bounds[1])
        last = int(bounds[2]) if bounds[2] is not None else first
        if not 1 <= first <= last <= 65535:
            raise ValueError(_PORT_ERROR)
        normalized.append(str(first) if first == last else f"{first}-{last}")
    return protocol, ",".join(dict.fromkeys(normalized))


def parse_port_matches(protocols, port_fields):
    if len(protocols) != len(port_fields):
        raise ValueError(_PAIR_ERROR)
    matches = dict.fromkeys(_match(protocol, ports) for protocol, ports in zip(protocols, port_fields))
    return [{"protocol": protocol, "ports": ports} for protocol, ports in matches]


def port_rules(matches):
    rules = []
    for match in matches:
        protocol, ports = _match(match["protocol"], match["ports"])
        rules.append(f"AND,((NETWORK,{protocol}),(DST-PORT,{ports.replace(',', '/')}))")
    return rules


def qualified_rules(transports, destinations, target):
    """Qualify each destination by a transport alternative or match transport alone."""
    destinations = tuple(dict.fromkeys(destinations))
    for transport in transports:
        if destinations:
            for destination in destinations:
                yield f"AND,(({transport}),({destination})),{target}"
        else:
            yield f"{transport},{target}"
