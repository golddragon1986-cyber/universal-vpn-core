"""Connections for HTTPS GeoDAT sources, with an optional Mihomo outbound."""

import socket
from contextlib import contextmanager


def routes():
    from routing_panel import available_main_routes, global_info

    return [route for route in available_main_routes(global_info())
            if route not in {"DIRECT", "TRANSIT", "REJECT", "PASS"}]


def validate(route):
    if route not in {"DIRECT", "SELECTOR"} and route not in routes():
        raise ValueError("Маршрут загрузки GeoDAT недоступен.")
    return route


@contextmanager
def connection_for(route="DIRECT", *, vpn_required=False, node_dns=None):
    from routing_panel import resolve_target

    target = resolve_target(route)
    if target == "DIRECT" and not vpn_required:
        yield socket.create_connection
        return
    if target not in routes():
        raise ValueError("Маршрут загрузки GeoDAT недоступен.")

    from dns_panel import route_socket
    from quick_speed import listener

    with listener(target, vpn_only=vpn_required, node_dns=node_dns) as port:
        if port is None:
            raise ValueError("Маршрут загрузки GeoDAT недоступен.")

        def connect(address, timeout):
            return route_socket(*address, listener_port=port, timeout=timeout)[0]

        yield connect
