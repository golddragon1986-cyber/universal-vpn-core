"""Translate portable Xray server outbounds into native Mihomo proxies."""

import ipaddress
import re
import uuid


_METADATA = {"address", "port", "email", "level"}
_SS_CIPHERS = {
    "aes-128-gcm": "aes-128-gcm",
    "aes-256-gcm": "aes-256-gcm",
    "chacha20-poly1305": "chacha20-ietf-poly1305",
    "chacha20-ietf-poly1305": "chacha20-ietf-poly1305",
    "xchacha20-poly1305": "xchacha20-ietf-poly1305",
    "xchacha20-ietf-poly1305": "xchacha20-ietf-poly1305",
    "2022-blake3-aes-128-gcm": "2022-blake3-aes-128-gcm",
    "2022-blake3-aes-256-gcm": "2022-blake3-aes-256-gcm",
    "2022-blake3-chacha20-poly1305": "2022-blake3-chacha20-poly1305",
}
_VMESS_CIPHERS = {"auto", "aes-128-gcm", "chacha20-poly1305"}
_TLS_FIELDS = {"serverName", "alpn", "fingerprint", "allowInsecure"}
_CONTROL = re.compile(r"[\x00-\x1f\x7f]")
_HEADER = re.compile(r"[A-Za-z0-9!#$%&'*+.^_`|~-]+")
_TRANSPORT_OPTIONS = {
    "tcp": {"tcpSettings", "rawSettings"},
    "ws": {"wsSettings"},
    "grpc": {"grpcSettings"},
    "xhttp": {"xhttpSettings"},
}


def _object(value, keys, message):
    if not isinstance(value, dict) or value.keys() - keys:
        raise ValueError(message)
    return value


def _one(value, message):
    if not isinstance(value, list) or len(value) != 1 or not isinstance(value[0], dict):
        raise ValueError(message)
    return value[0]


def _text(value, label, *, empty=False):
    if not isinstance(value, str) or (not value and not empty) or len(value) > 2048 or _CONTROL.search(value):
        raise ValueError(f"Некорректное поле {label} в Xray JSON.")
    return value


def _metadata(record):
    if "level" in record and (type(record["level"]) is not int or record["level"] != 0):
        raise ValueError("Пользовательские уровни Xray не поддерживаются.")


def _endpoint(record):
    address = _text(record.get("address"), "address")
    if address.startswith("[") and address.endswith("]"):
        address = address[1:-1]
    if ":" in address:
        try:
            address = str(ipaddress.IPv6Address(address))
        except ValueError:
            raise ValueError("Некорректный адрес сервера в Xray JSON.") from None
    elif not address or re.search(r"[\s/\\#?@\[\]]", address):
        raise ValueError("Некорректный адрес сервера в Xray JSON.")
    port = record.get("port")
    if isinstance(port, str) and re.fullmatch(r"[0-9]{1,5}", port):
        port = int(port)
    if type(port) is not int or not 1 <= port <= 65535:
        raise ValueError("Некорректный порт сервера в Xray JSON.")
    _metadata(record)
    return address, port


def _server(settings, legacy_key, keys):
    message = "В Xray JSON ожидаются настройки одного сервера."
    _object(settings, keys | {legacy_key}, message)
    if legacy_key not in settings:
        return settings
    if len(settings) != 1:
        raise ValueError(message)
    return _object(_one(settings[legacy_key], message), keys, message)


def _shadowsocks(settings):
    server = _server(settings, "servers", _METADATA | {"method", "password"})
    cipher = _SS_CIPHERS.get(_text(server.get("method"), "method"))
    if cipher is None:
        raise ValueError("Этот шифр Shadowsocks не поддерживается при импорте Xray JSON.")
    return server, {"type": "ss", "cipher": cipher, "password": _text(server.get("password"), "password")}


def _trojan(settings):
    server = _server(settings, "servers", _METADATA | {"password"})
    return server, {"type": "trojan", "password": _text(server.get("password"), "password")}


def _vmess(settings):
    auth_keys = {"id", "security", "alterId", "level", "email", "experiments"}
    server = _server(settings, "vnext", _METADATA | auth_keys | {"users"})
    user = server
    if "users" in server:
        if settings is server or server.keys() - (_METADATA | {"users"}):
            raise ValueError("В Xray JSON ожидается один пользователь VMess.")
        message = "В Xray JSON ожидается один пользователь VMess."
        user = _object(_one(server["users"], message), auth_keys, message)
    _metadata(user)
    if user.get("experiments") not in (None, ""):
        raise ValueError("Экспериментальные параметры VMess не поддерживаются.")
    try:
        identity = str(uuid.UUID(_text(user.get("id"), "id")))
    except ValueError:
        raise ValueError("Для VMess в Xray JSON требуется UUID.") from None
    alter_id = user.get("alterId", 0)
    cipher = _text(user.get("security", "auto"), "security")
    if type(alter_id) is not int or alter_id != 0:
        raise ValueError("VMess с устаревшим alterId не поддерживается.")
    if cipher not in _VMESS_CIPHERS:
        raise ValueError("Этот шифр VMess не поддерживается при импорте Xray JSON.")
    return server, {"type": "vmess", "uuid": identity, "alterId": 0, "cipher": cipher}


def _socks(settings):
    auth_keys = {"user", "pass", "level", "email"}
    server = _server(settings, "servers", _METADATA | auth_keys | {"users"})
    auth = server
    if "users" in server:
        message = "В Xray JSON ожидается один пользователь SOCKS5."
        if settings is server or server.keys() - (_METADATA | {"users"}):
            raise ValueError(message)
        auth = _object(_one(server["users"], message), auth_keys, message)
    _metadata(auth)
    fields = {"type": "socks5"}
    if "user" in auth or "pass" in auth:
        fields.update(username=_text(auth.get("user"), "user"), password=_text(auth.get("pass"), "pass"))
        if any(len(fields[key].encode("utf-8")) > 255 for key in ("username", "password")):
            raise ValueError("Слишком длинные учётные данные SOCKS5.")
    return server, fields


_CONVERTERS = {"shadowsocks": _shadowsocks, "trojan": _trojan, "vmess": _vmess, "socks": _socks}


def _http_headers(headers):
    message = "Некорректные HTTP-заголовки в Xray JSON."
    if not isinstance(headers, dict) or any(not isinstance(key, str) or not _HEADER.fullmatch(key) for key in headers):
        raise ValueError(message)
    if len({key.lower() for key in headers}) != len(headers):
        raise ValueError(message)
    return {key: _text(value, "headers", empty=True) for key, value in headers.items()}


def _websocket(settings):
    opts = _object(settings, {"path", "host", "headers"}, "Дополнительные параметры WebSocket не поддерживаются.")
    path = _text(opts.get("path", ""), "path", empty=True) or "/"
    if not path.startswith("/"):
        raise ValueError("Путь WebSocket должен начинаться с косой черты.")
    values = _http_headers(opts.get("headers", {}))
    if host := _text(opts.get("host", ""), "host", empty=True):
        values = {key: value for key, value in values.items() if key.lower() != "host"}
        values["Host"] = host
    return {"path": path, **({"headers": values} if values else {})}


def _grpc(settings):
    opts = _object(settings, {"serviceName", "multiMode"}, "Дополнительные параметры gRPC не поддерживаются.")
    if opts.get("multiMode", False) is not False:
        raise ValueError("Режим gRPC multiMode не поддерживается.")
    return {"grpc-service-name": _text(opts.get("serviceName", ""), "serviceName", empty=True)}


def _xhttp(settings):
    message = "Дополнительные параметры XHTTP не поддерживаются."
    opts = _object(settings, {"path", "host", "mode", "headers", "extra"}, message)
    path = _text(opts.get("path", ""), "path", empty=True) or "/"
    if not path.startswith("/"):
        raise ValueError("Путь XHTTP должен начинаться с косой черты.")
    host = _text(opts.get("host", ""), "host", empty=True)
    mode = _text(opts.get("mode", ""), "mode", empty=True) or "auto"
    if mode not in {"auto", "stream-one", "stream-up", "packet-up"}:
        raise ValueError("Этот режим XHTTP не поддерживается.")
    # Xray's extra object replaces the ordinary option fields except path, host and mode.
    source = _object(opts["extra"], {"headers"}, message) if "extra" in opts else opts
    headers = _http_headers(source.get("headers", {}))
    if any(key.lower() == "host" for key in headers):
        raise ValueError("Для XHTTP укажите host отдельным полем.")
    return {"path": path, "mode": mode, **({"host": host} if host else {}),
            **({"headers": headers} if headers else {})}


def _transport(stream, transports, security_fields):
    message = "Этот транспорт Xray не поддерживается в Mihomo."
    if not isinstance(stream, dict):
        raise ValueError(message)
    network = stream.get("network", "tcp")
    network = "tcp" if network == "raw" else network
    if not isinstance(network, str) or network not in transports:
        raise ValueError(message)
    _object(stream, {"network", "security"} | security_fields | _TRANSPORT_OPTIONS[network],
            "Дополнительные параметры транспорта Xray не поддерживаются.")
    fields = {"network": network}
    if network == "tcp":
        for key in ("tcpSettings", "rawSettings"):
            settings = stream.get(key)
            raw = _object({} if settings is None else settings,
                          {"header"}, "Дополнительные параметры TCP не поддерживаются.")
            if raw.get("header") not in (None, {}, {"type": "none"}):
                raise ValueError("Подмена заголовков TCP в Xray JSON не поддерживается.")
    elif network == "ws":
        fields["ws-opts"] = _websocket(stream.get("wsSettings", {}))
    elif network == "grpc":
        fields["grpc-opts"] = _grpc(stream.get("grpcSettings", {}))
    else:
        fields["xhttp-opts"] = _xhttp(stream.get("xhttpSettings", {}))
    return fields


def vless_transport(stream):
    """Translate transport fields while leaving TLS and REALITY to the caller."""
    fields = _transport(stream, _TRANSPORT_OPTIONS, {"tlsSettings", "realitySettings"})
    if fields["network"] == "ws" and stream.get("security") == "reality":
        raise ValueError("Mihomo не поддерживает сочетание WebSocket и REALITY.")
    return fields


def _tls(stream, node, network):
    security = stream.get("security", "none")
    supplied = stream.get("tlsSettings", {})
    if security == "none" and not supplied and node["type"] != "trojan":
        return
    if security != "tls" or node["type"] == "ss":
        raise ValueError("Этот режим безопасности Xray не поддерживается для данного протокола.")
    allowed = _TLS_FIELDS if node["type"] != "socks5" else {"allowInsecure", "serverName"}
    opts = _object(supplied, allowed, "Дополнительные параметры TLS в Xray JSON не поддерживаются.")
    if node["type"] != "trojan":
        node["tls"] = True
    if "serverName" in opts:
        servername = _text(opts["serverName"], "serverName", empty=True)
        if node["type"] == "socks5":
            if servername and servername != node["server"]:
                raise ValueError("Отдельное имя TLS для SOCKS5 не поддерживается в Mihomo.")
        elif servername:
            node["sni" if node["type"] == "trojan" else "servername"] = servername
    if "fingerprint" in opts:
        node["client-fingerprint"] = _text(opts["fingerprint"], "fingerprint")
    if "alpn" in opts:
        alpn = opts["alpn"]
        if not isinstance(alpn, list) or any(not isinstance(value, str) or not value or _CONTROL.search(value) for value in alpn):
            raise ValueError("Некорректный список ALPN в Xray JSON.")
        transport_alpn = {"ws": ["http/1.1"], "grpc": ["h2"]}.get(network)
        if alpn and transport_alpn and alpn != transport_alpn:
            raise ValueError("Этот список ALPN несовместим с выбранным транспортом Mihomo.")
        if alpn:
            node["alpn"] = alpn.copy()
    if "allowInsecure" in opts:
        if type(opts["allowInsecure"]) is not bool:
            raise ValueError("Некорректное поле allowInsecure в Xray JSON.")
        node["skip-cert-verify"] = opts["allowInsecure"]


def parse_mihomo_outbound(outbound, name):
    """Translate a single server without reading files or invoking an engine."""
    data = _object(outbound, {"tag", "protocol", "settings", "streamSettings", "mux"},
                   "Дополнительные параметры выхода Xray не поддерживаются.")
    protocol = data.get("protocol")
    if not isinstance(protocol, str) or protocol not in _CONVERTERS:
        raise ValueError("Протокол выхода Xray не поддерживается при импорте в Mihomo.")
    if "mux" in data:
        mux = _object(data["mux"], {"enabled", "concurrency", "xudpConcurrency", "xudpProxyUDP443"},
                      "Дополнительные параметры Xray Mux не поддерживаются.")
        if mux.get("enabled", False) is not False:
            raise ValueError("Активный Xray Mux не поддерживается при импорте в Mihomo.")
    server, fields = _CONVERTERS[protocol](data.get("settings"))
    address, port = _endpoint(server)
    node = {"name": name, "server": address, "port": port, "udp": True, **fields}
    stream = data.get("streamSettings", {})
    transports = {"tcp", "ws", "grpc"} if node["type"] in {"trojan", "vmess"} else {"tcp"}
    transport = _transport(stream, transports, {"tlsSettings"})
    network = transport["network"]
    if node["type"] in {"ss", "socks5"}:
        del transport["network"]
    node.update(transport)
    _tls(stream, node, network)
    return node
