from ui_i18n import text as _ui
"""Persistent VPN subscriptions and scoped node checks."""
import base64
import copy
import hashlib
import html
import http.client
import ipaddress
import json
import os
import re
import socket
import ssl
import time
import uuid
from collections import Counter
from contextlib import nullcontext
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import urljoin, urlsplit
from zoneinfo import ZoneInfo

import proxy_manager as manager
import vpn_clients as clients
from durable_io import write
from vpn_connection_overrides import merge_overrides, same_connection
from vpn_import import TYPES, parse, unique

HAPP_UA = "Happ/4.1.1/Windows/2608211947607"
PROFILES = {"standard": "Обычный", "happ": "Happ", "happ-hwid": "Happ + HWID"}
HWID = Path("/etc/mihomo/.subscription-hwid")
MAX_BYTES = 2 * 1024 * 1024
MAX_NODES = 200
RECORD_ERRORS = (TypeError, KeyError, ValueError, AttributeError, OverflowError)
DEFAULT_USAGE_INTERVAL = 5
MAX_USAGE_INTERVAL = 10080
HAPP_HEADERS = ("profile-title", "profile-update-interval", "profile-web-page-url",
                "support-url", "announce", "announce-url", "providerid", "routing", "routing-enable")


def usage_interval(sub):
    return sub.get("usage_interval", DEFAULT_USAGE_INTERVAL)


def installation_hwid():
    if not HWID.exists():
        write(HWID, (str(uuid.uuid4()) + "\n").encode("ascii"))
    return str(uuid.UUID(HWID.read_text(encoding="ascii").strip()))


def fetch(url, profile, *, info_only=False):
    headers = {"User-Agent": "Mihomo-Control/1.0" if profile == "standard" else HAPP_UA}
    if profile == "happ-hwid":
        headers["X-Hwid"] = installation_hwid()
    context = ssl.create_default_context()
    origin = None
    for _ in range(6):
        target, port, addresses = subscription_target(url)
        endpoint = (target.hostname, port)
        if origin is not None and endpoint != origin:
            headers.pop("X-Hwid", None)
        origin = endpoint
        status, location, body, userinfo, envelope = fetch_subscription_response(
            target, port, addresses, headers, context, info_only=info_only,
        )
        if status == 200 and info_only and not userinfo and profile in ("happ", "happ-hwid"):
            # Some Happ feeds provide quota and expiry only in body comments.
            status, location, body, userinfo, envelope = fetch_subscription_response(
                target, port, addresses, headers, context,
            )
        if status == 200:
            if len(body) > MAX_BYTES:
                raise ValueError("Ответ подписки превышает 2 МиБ.")
            text = body.decode("utf-8-sig", errors="replace").strip()
            metadata = {}
            if profile in ("happ", "happ-hwid"):
                from vpn_happ_subscription import parse_envelope

                text, metadata = parse_envelope(text, envelope)
            usage = parse_userinfo(userinfo or metadata.pop("subscription-userinfo", None))
            return text, usage, metadata
        if status not in (301, 302, 303, 307, 308) or not location:
            raise ValueError(f"Источник подписки вернул HTTP {status}.")
        url = urljoin(url, location)
    raise ValueError("Слишком много перенаправлений при загрузке подписки.")


def subscription_target(url):
    invalid_url = "Нужен публичный HTTPS-адрес подписки с допустимым портом."
    try:
        target = urlsplit(url)
        port = 443 if target.port is None else target.port
        if (target.scheme != "https" or not target.hostname or target.username is not None
                or not 1 <= port <= 65535 or target.fragment or len(url) > 4096
                or any(ord(char) <= 32 or ord(char) == 127 for char in url)):
            raise ValueError
    except ValueError:
        raise ValueError(invalid_url) from None
    try:
        addresses = socket.getaddrinfo(target.hostname, port, type=socket.SOCK_STREAM)
    except OSError:
        raise ValueError("Не удалось разрешить имя сервера подписки по DNS.") from None
    if not addresses or any(not ipaddress.ip_address(a[4][0]).is_global for a in addresses):
        raise ValueError(invalid_url)
    return target, port, addresses


def fetch_subscription_response(target, port, addresses, headers, context, *, progress=None, info_only=False,
                                connect=socket.create_connection, sink=None, max_bytes=MAX_BYTES):
    class PinnedHTTPS(http.client.HTTPSConnection):
        def connect(self):
            raw = connect(addresses[0][4][:2], self.timeout)
            try:
                self.sock = self._context.wrap_socket(raw, server_hostname=self.host)
            except Exception:
                raw.close()
                raise

    conn = PinnedHTTPS(target.hostname, port=port, timeout=15, context=context)
    try:
        path = target.path or "/"
        if target.query:
            path += "?" + target.query
        conn.request("GET", path, headers=headers)
        response = conn.getresponse()
        data = b""
        if response.status == 200 and not info_only:
            if sink is not None:
                written = 0
                while chunk := response.read(64 * 1024):
                    written += len(chunk)
                    if written > max_bytes:
                        raise ValueError("Размер файла GeoDAT превышает допустимый предел.")
                    sink.write(chunk)
            elif progress is None:
                data = response.read(max_bytes + 1)
            else:
                chunks = bytearray()
                progress(0)
                while len(chunks) <= max_bytes:
                    chunk = response.read1(min(64 * 1024, max_bytes + 1 - len(chunks)))
                    if not chunk:
                        break
                    chunks.extend(chunk)
                    progress(len(chunks))
                data = bytes(chunks)
        envelope = {key: value for key in HAPP_HEADERS if (value := response.getheader(key))}
        return (response.status, response.getheader("Location"), data,
                response.getheader("Subscription-Userinfo") if response.status == 200 else None, envelope)
    except (OSError, http.client.HTTPException, UnicodeError):
        raise ValueError("Ошибка HTTPS при загрузке подписки.") from None
    finally:
        conn.close()


def parse_userinfo(header):
    """Parse provider-reported bytes and Unix expiry; ignore malformed fields."""
    if not header or len(header) > 1024:
        return None
    result = {}
    for item in header.split(";"):
        key, sep, value = item.partition("=")
        key, value = key.strip().lower(), value.strip()
        if sep and key in ("upload", "download", "total", "expire") and re.fullmatch(r"[0-9]{1,19}", value):
            number = int(value)
            if number <= 2**63 - 1:
                result[key] = number
    return result or None


def format_bytes(value):
    amount = float(value)
    units = ("Б", "КиБ", "МиБ", "ГиБ", "ТиБ", "ПиБ")
    index = 0
    while amount >= 1024 and index < len(units) - 1:
        amount /= 1024
        index += 1
    number = f"{amount:.1f}".rstrip("0").rstrip(".") if index else str(value)
    return number + " " + _ui(units[index])


def usage_html(usage):
    if not isinstance(usage, dict):
        return f'<span class="vpn-subscription-usage" data-vpn-usage>{html.escape(_ui("Лимит и срок: провайдер не сообщил"))}</span>'
    parts = []
    summary = []
    upload, download, total, expiry = (usage.get(key) for key in ("upload", "download", "total", "expire"))
    if isinstance(upload, int) and isinstance(download, int):
        used = upload + download
        parts.append(f'{_ui("Использовано")} {format_bytes(used)}')
        if isinstance(total, int):
            parts[-1] += f' / {format_bytes(total)}' if total else f' · {_ui("без лимита")}'
            if total:
                parts.append(f'{_ui("Осталось")} {format_bytes(max(0, total - used))}')
                summary.append(f'{_ui("Осталось")} {format_bytes(max(0, total - used))} / {format_bytes(total)}')
            else:
                summary.append(f'{format_bytes(used)} · {_ui("без лимита")}')
        else:
            summary.append(parts[-1])
        parts.append(f'↓ {format_bytes(download)} / ↑ {format_bytes(upload)}')
    elif isinstance(total, int):
        parts.append(f'{_ui("Лимит")} {format_bytes(total)}' if total else _ui("Без лимита трафика"))
        summary.append(parts[-1])
    if isinstance(expiry, int):
        if expiry == 0:
            parts.append(_ui("Без срока действия"))
            summary.append(_ui("Без срока действия"))
        else:
            try:
                date = datetime.fromtimestamp(expiry, ZoneInfo("Europe/Moscow")).strftime("%d.%m.%Y %H:%M MSK")
                parts.append(f'{_ui("Срок до")} {date}')
                summary.append(f'{_ui("Срок до")} {date[:10]}')
            except (OverflowError, OSError, ValueError):
                pass
    if not parts:
        parts.append(_ui("Лимит и срок: провайдер не сообщил"))
    if not summary:
        summary = parts
    return ('<span class="vpn-subscription-usage" data-vpn-usage title="'
            + html.escape(" · ".join(parts), quote=True) + '">'
            + html.escape(" · ".join(summary)) + '</span>')


def xray_vless(outbound, name, engine):
    settings = outbound["settings"]
    server, = settings["vnext"]
    user, = server["users"]
    stream = outbound.get("streamSettings", {})
    security = stream.get("security", "none")
    node = {"name": name, "type": "vless", "server": server["address"],
            "port": int(server["port"]), "uuid": user["id"], "udp": True}
    if engine == "xray":
        if set(outbound) - {"tag", "protocol", "settings", "streamSettings", "mux", "sendThrough"}:
            raise ValueError("Xray outbound содержит параметры, требующие отдельной поддержки.")
        if stream.get("sockopt", {}).get("dialerProxy") or outbound.get("proxySettings"):
            raise ValueError("Цепочки Xray outbound пока не поддерживаются.")
        node["xray_outbound"] = copy.deepcopy(outbound)
        return node
    encryption = user.get("encryption", "none")
    if encryption != "none":
        # Keep the entire VLESS Encryption value, including the provider key.
        # As for VLESS links, Mihomo validates the actual parameters before save.
        if (engine != "mihomo" or not isinstance(encryption, str)
                or not encryption.startswith("mlkem768x25519plus.")):
            raise ValueError("Этот профиль Xray требует движок Xray.")
        node["encryption"] = encryption
    if (security not in ("none", "reality", "tls")
            or set(user) - {"id", "encryption", "flow", "level", "email"}
            or set(outbound) - {"tag", "protocol", "settings", "streamSettings"}
            or set(settings) - {"vnext"} or set(server) - {"address", "port", "users"}):
        raise ValueError("Этот профиль Xray требует движок Xray.")
    from vpn_xray_outbound import vless_transport

    node.update(vless_transport(stream))
    if user.get("flow"):
        node["flow"] = user["flow"]
    if security != "none":
        opts = stream.get(security + "Settings", {})
        allowed = {"serverName", "fingerprint", "publicKey", "password", "shortId", "show"} if security == "reality" else {"serverName", "fingerprint", "allowInsecure", "alpn"}
        if set(opts) - allowed:
            raise ValueError("Дополнительные параметры TLS/REALITY требуют Xray.")
        node["tls"] = True
        if opts.get("serverName"):
            node["servername"] = opts["serverName"]
        if opts.get("fingerprint"):
            node["client-fingerprint"] = opts["fingerprint"]
        if security == "reality":
            node["reality-opts"] = {"public-key": opts.get("password") or opts["publicKey"],
                                    "short-id": opts.get("shortId", "")}
            if os.environ.get("MIHOMO_REALITY_COMPAT") == "1":
                node["reality-opts"]["support-x25519mlkem768"] = True
            if engine == "mihomo" and (client_version := manager.reality_client_version()):
                node["reality-opts"]["client-version"] = client_version
        elif opts.get("allowInsecure"):
            node["skip-cert-verify"] = True
        if alpn := opts.get("alpn"):
            expected = {"ws": ["http/1.1"], "grpc": ["h2"]}.get(node["network"])
            if (not isinstance(alpn, list) or not all(isinstance(item, str) and item for item in alpn)
                    or (expected is not None and alpn != expected)):
                raise ValueError("Параметр ALPN в Xray JSON несовместим с транспортом Mihomo.")
            node["alpn"] = alpn
    if websocket := node.get("ws-opts"):
        headers = websocket.setdefault("headers", {})
        if not any(key.lower() == "host" for key in headers):
            headers["Host"] = server["address"]
        if security == "tls":
            node.setdefault("servername", server["address"])
    return node


def subscription_node(node):
    if (not isinstance(node, dict) or node.get("type") not in TYPES
            or not isinstance(node.get("name"), str) or not node["name"].strip()
            or not isinstance(node.get("server"), str) or not node["server"].strip()):
        raise ValueError("Invalid subscription connection")
    port = node.get("port")
    if isinstance(port, str) and re.fullmatch(r"[0-9]{1,5}", port):
        port = int(port)
    if type(port) is not int or not 1 <= port <= 65535:
        raise ValueError("Invalid subscription port")
    if node.get("dialer-proxy"):
        raise ValueError("Subscription connection requires another proxy")
    if "uuid" in node and not isinstance(node["uuid"], str):
        raise ValueError("Invalid subscription UUID")
    if outbound := node.get("xray_outbound"):
        endpoints = outbound["settings"]["vnext"]
        if (not isinstance(endpoints, list) or not endpoints
                or not isinstance(outbound.get("streamSettings", {}), dict)):
            raise ValueError("Invalid native Xray connection")
        for endpoint in endpoints:
            if not isinstance(endpoint["address"], str) or not 1 <= int(endpoint["port"]) <= 65535:
                raise ValueError("Invalid native Xray endpoint")
    normalized = {**node, "port": port}
    json.dumps(normalized, allow_nan=False)
    return normalized


def parse_response(text, engine, *, profile_groups=None, happ_metadata=None, skipped=None):
    from vpn_subscription_yaml import looks_like_yaml, parse_mihomo_yaml

    if re.fullmatch(r"[A-Za-z0-9+/_=\s-]+", text):
        compact = "".join(text.split())
        try:
            decoded = base64.b64decode(compact + "=" * (-len(compact) % 4),
                                       altchars=b"-_", validate=True).decode("utf-8-sig")
            if (decoded.lstrip().startswith(("{", "[")) or "://" in decoded
                    or (engine == "mihomo" and looks_like_yaml(decoded))):
                text = decoded
        except ValueError:
            pass
    skipped = [] if skipped is None else skipped
    try:
        data = json.loads(text)
    except ValueError:
        data = None
    except RecursionError:
        raise ValueError("Ответ подписки не поддерживается выбранным движком или имеет неверный формат.") from None
    profiles = data if isinstance(data, list) else [data]
    nodes = []
    try:
        xray_document = any(isinstance(p, dict) and "outbounds" in p for p in profiles)
        if xray_document:
            profile_names = Counter()
            candidate_count = 0
            for profile_index, profile in enumerate(profiles, 1):
                if not isinstance(profile, dict) or not isinstance(profile.get("outbounds"), list):
                    skipped.append(profile_index)
                    continue
                members = []
                complete = True
                for outbound_index, outbound in enumerate(profile["outbounds"], 1):
                    if isinstance(outbound, dict) and outbound.get("protocol") in ("freedom", "blackhole", "dns"):
                        continue
                    candidate_count += 1
                    if candidate_count > MAX_NODES:
                        raise ValueError("Too many subscription connections")
                    try:
                        protocol = outbound["protocol"]
                        if xray_placeholder(outbound):
                            continue
                        name = profile.get("remarks") or outbound.get("tag") or protocol.upper()
                        if protocol == "vless":
                            node = xray_vless(outbound, name, engine)
                        elif engine == "mihomo":
                            from vpn_xray_outbound import parse_mihomo_outbound

                            node = parse_mihomo_outbound(outbound, name)
                        else:
                            raise ValueError("Unsupported Xray outbound protocol")
                        node = subscription_node(node)
                        if is_placeholder(node):
                            continue
                    except RECORD_ERRORS:
                        skipped.append(outbound_index)
                        complete = False
                        continue
                    nodes.append(node)
                    if profile_groups is not None:
                        members.append((node, outbound))
                if members or (not complete and profile.get("remarks")):
                    # Preserve occurrence-based route IDs even if an earlier
                    # profile with the same title failed in this response.
                    label = source_label(str(profile.get("remarks") or members[0][0]["name"])).casefold()
                    profile_names[label] += 1
                    if complete and members:
                        profile_groups.append(_profile_group(profile, members, label, profile_names[label]))
        else:
            if engine == "mihomo" and data is None and looks_like_yaml(text):
                candidates = parse_mihomo_yaml(text, max_nodes=MAX_NODES, skipped=skipped)
            else:
                candidates = parse(text, max_nodes=MAX_NODES, skipped=skipped)
            for index, candidate in enumerate(candidates, 1):
                try:
                    node = subscription_node(candidate)
                except RECORD_ERRORS:
                    skipped.append(index)
                    continue
                if not is_placeholder(node):
                    nodes.append(node)
    except (*RECORD_ERRORS, ImportError, RecursionError):
        raise ValueError("Ответ подписки не поддерживается выбранным движком или имеет неверный формат.") from None
    if not 1 <= len(nodes) <= MAX_NODES:
        raise ValueError("Подписка не содержит поддерживаемых соединений или превышает ограничение в 200 узлов.")
    if engine == "mihomo" and profile_groups is not None and not xray_document:
        profile_groups.extend(happ_route_groups(nodes, happ_metadata or {}))
    return nodes


def is_placeholder(node):
    return (node.get("server") in ("0.0.0.0", "::")
            or node.get("uuid") == "00000000-0000-0000-0000-000000000000")


def xray_placeholder(outbound):
    settings = outbound.get("settings", {})
    endpoints = settings.get("vnext") or settings.get("servers")
    if isinstance(endpoints, list) and len(endpoints) == 1:
        settings = endpoints[0]
    return settings.get("address") in ("0.0.0.0", "::")


def happ_route_groups(nodes, metadata):
    routing = metadata.get("routing", {})
    if (routing.get("action") not in {"add", "onadd"}
            or metadata.get("routing-enable") in (False, "false", "0")):
        return []
    profile = routing["profile"]
    groups, names = [], Counter()
    for node in nodes:
        label = source_label(node["name"]).casefold()
        names[label] += 1
        key = hashlib.sha256(json.dumps(["happ-routing", label, names[label]], ensure_ascii=False).encode()).hexdigest()
        protocol, *details = connection_details({"proxy": node})
        groups.append({
            "key": key, "happ_routing": profile, "source": {}, "happ_proxy": node,
            "tag_keys": [("proxy", identity(node))],
            "display": {"name": node["name"], "protocol": protocol,
                        "transport": details[0] if details else "",
                        "security": details[1] if len(details) > 1 else "", "format": "Happ"},
        })
    return groups


def normalized_server(value):
    server = str(value).strip().rstrip(".").lower()
    try:
        return str(ipaddress.ip_address(server.removeprefix("[").removesuffix("]")))
    except ValueError:
        return server


def connection_endpoint(node):
    return node["type"].lower(), normalized_server(node["server"]), int(node["port"])


def provider_connection(node):
    return node.get("connection_provider") or clients.canonical(node)


def refresh_connection(previous, provider):
    if not previous or "connection_provider" not in previous:
        return provider, []
    return merge_overrides(provider_connection(previous), clients.canonical(previous), provider,
                           previous.get("connection_conflicts", ()))


def replacement_matches(candidate, predecessor, source, key):
    current = clients.canonical(candidate)
    if "connection_provider" not in predecessor:
        return identity(current) == key
    expected, _ = refresh_connection(predecessor, {**source, "name": current["name"]})
    return same_connection(current, expected)


def identity(node):
    """Compare the imported connection independently of its display label."""
    profile = copy.deepcopy(node)
    profile.pop("name", None)
    profile["type"], profile["server"], profile["port"] = connection_endpoint(profile)
    # This local compatibility flag is absent from Xray subscriptions. Its
    # introduction must update an existing node instead of replacing it.
    if isinstance(profile.get("reality-opts"), dict):
        profile["reality-opts"].pop("support-x25519mlkem768", None)
        profile["reality-opts"].pop("client-version", None)
    if "uuid" in profile:
        try:
            profile["uuid"] = str(uuid.UUID(profile["uuid"]))
        except ValueError:
            pass
    if outbound := profile.get("xray_outbound"):
        # The managed client replaces the outbound tag with its own unique tag.
        outbound.pop("tag", None)
        for endpoint in outbound["settings"]["vnext"]:
            endpoint["address"] = normalized_server(endpoint["address"])
            endpoint["port"] = int(endpoint["port"])
    raw = json.dumps(profile, sort_keys=True, separators=(",", ":")).encode()
    return hashlib.sha256(raw).hexdigest()


def _profile_group(profile, members, label, occurrence):
    transports = []
    security_modes = []
    tag_keys = []
    for node, outbound in members:
        stream = outbound.get("streamSettings", {})
        transport = str(stream.get("network") or "tcp").upper()
        transports.append("TCP" if transport == "RAW" else transport)
        security_modes.append(str(stream.get("security") or "none").upper())
        tag_keys.append((outbound.get("tag"), identity(node)))
    profile_key = hashlib.sha256(json.dumps([label, occurrence], ensure_ascii=False).encode()).hexdigest()
    standalone = len(members) == 1 and not (profile.get("routing") or profile.get("dns"))
    return {
        "key": profile_key,
        "display": {
            "name": str(members[0][0]["name"]),
            "protocol": " / ".join(dict.fromkeys(node["type"].upper() for node, _ in members)),
            "transport": " / ".join(dict.fromkeys(transports)),
            "security": " / ".join(dict.fromkeys(security_modes)),
            "format": "JSON",
            **({"standalone": True} if standalone else {}),
        },
        "source": profile,
        "tag_keys": tag_keys,
    }


def _provider_index(nodes, subscription_id):
    names = {}
    profile_routes = {}
    for node in nodes:
        if node.get("subscription") == subscription_id and not node.get("stale"):
            if profile_key := node.get("provider_profile_key"):
                profile_routes[profile_key] = node
                continue
            key = node.get("source_key") or identity(provider_connection(node))
            names.setdefault(key, []).append(node["proxy"]["name"])
    return names, profile_routes


def _member_names(keys, names):
    return list(dict.fromkeys(name for key in keys for name in names.get(key, ())))


def _resolve_provider_profiles(groups, nodes, subscription_id):
    if not groups:
        return []
    from vpn_profile_inspection import source_policy_snapshot

    names, profile_routes = _provider_index(nodes, subscription_id)
    profiles = []
    for group in groups:
        profile_route = profile_routes.get(group["key"])
        if profile_route and "provider_profile_member_keys" in profile_route:
            keys = profile_route["provider_profile_member_keys"]
        else:
            tags = profile_route.get("provider_profile_tags") if profile_route else None
            keys = dict.fromkeys(key for tag, key in group["tag_keys"] if tags is None or tag in tags)
        profile = {**group["display"], "members": _member_names(keys, names)}
        if "happ_routing" in group:
            from vpn_happ_routing import profile_snapshot

            try:
                snapshot = profile_snapshot(group["happ_routing"])
            except ValueError:
                snapshot = None
        else:
            snapshot = source_policy_snapshot(group["source"])
        if snapshot is not None:
            profile["source_policy"] = snapshot
        if profile_route:
            profile["route"] = profile_route["proxy"]["name"]
        profiles.append(profile)
    return profiles


def _update_provider_profiles(subscription, groups, nodes, subscription_id, *, partial=False):
    profiles = _resolve_provider_profiles(groups, nodes, subscription_id)
    if partial:
        # Never discard the last working scenario because a different entry
        # failed to import. Only replace profiles resolved in this response.
        routes = {item["route"] for item in profiles if item.get("route")}
        plain = {(item["name"], tuple(item["members"])) for item in profiles if not item.get("route")}
        for item in subscription.get("provider_profiles", ()):
            if item.get("route") in routes or (not item.get("route") and
                    (item.get("name"), tuple(item.get("members", ()))) in plain):
                continue
            profiles.append(item)
    if profiles:
        subscription["provider_profiles"] = profiles
    else:
        subscription.pop("provider_profiles", None)


def _set_profile_members(node, tag_keys, db=None):
    model = node["provider_profile"]
    if node.get("provider_pool_settings"):
        from vpn_profile_runtime import connection_model

        model = connection_model(node, db=db)
    policy = model["policy"]
    tags = dict.fromkeys(tag for tag in [*policy["candidate_tags"], policy["fallback_tag"]] if tag)
    node["provider_profile_tags"] = list(tags)
    node["provider_profile_member_keys"] = list(dict.fromkeys(key for tag, key in tag_keys if tag in tags))


def sync_profile_members(db, node):
    """Update the subscription's disclosure row after changing the active pool."""
    if not (tag_keys := node.get("provider_profile_tag_keys")):
        return
    _set_profile_members(node, tag_keys.items(), db)
    subscription = db.get("subscriptions", {}).get(node["subscription"], {})
    for profile in subscription.get("provider_profiles", ()):
        if profile.get("route") == node["proxy"]["name"]:
            names, _ = _provider_index(db["nodes"], node["subscription"])
            profile["members"] = _member_names(node["provider_profile_member_keys"], names)
            break


def _update_provider_routes(compiled, subscription_id, subscription, nodes, used, build_proxy):
    from profile_scenario_store import replace_model

    existing = {node["provider_profile_key"]: node for node in nodes
                if node.get("subscription") == subscription_id and node.get("provider_profile_key")}
    retained = set()
    for group, model in compiled:
        profile_key = group["key"]
        node = existing.get(profile_key)
        if node is None:
            proxy = {"name": "profile-" + profile_key[:12] + "-" + subscription["name"], "type": "socks5"}
            name = unique(proxy, used)["name"]
            node = {"proxy": {"name": name}, "balance": False, "subscription": subscription_id,
                    "provider_profile_key": profile_key}
            nodes.append(node)
        name = node["proxy"]["name"]
        replace_model(node, model)
        # Source identities depend on the subscription engine. Persist the original
        # mapping for switchable pools instead of re-hashing converted Mihomo proxies.
        if model.get("pool_groups"):
            node["provider_profile_tag_keys"] = dict(group["tag_keys"])
        else:
            node.pop("provider_profile_tag_keys", None)
        _set_profile_members(node, group["tag_keys"])
        node.update(client="mihomo",
                    source_label=group["display"]["name"],
                    proxy=build_proxy(name, nodes))
        node.pop("stale", None)
        retained.add(name)
    return retained


def source_label(name):
    return re.sub(r"(?i)[\s_-]+\d+(?:[.,]\d+)?\s*[KMGT]i?B[\s_-]+\d+\s*D$", "", name).strip() or name


def pinned_channels(names):
    from profile_requirements import pinned_names

    return pinned_names(names)


def replacement_ready(node):
    try:
        delay = manager.delay(node["proxy"]["name"], expected=204)
        return type(delay) in (int, float) and delay > 0
    except (OSError, ValueError):
        return False


def refresh(subscription_id, name=None, url=None, engine=None, profile=None, *,
            before_apply=None, report=None, _fetched=None, _timings=None, _profile_groups=None,
            _skipped=(), _verify_candidates=False):
    requested = (name, url, engine, profile)
    timings = {} if _timings is None else _timings
    skipped = list(_skipped)
    runtime_skipped = 0
    incompatible_profiles = set()
    has_bittorrent_rule = False

    def stage(label):
        if report:
            report(label)
        return time.monotonic()

    def elapsed(label, start):
        timings[label] = timings.get(label, 0) + time.monotonic() - start

    def finish(message):
        if skipped or runtime_skipped:
            message += (f" Пропущено несовместимых или повреждённых записей: {len(skipped) + runtime_skipped}. "
                        "Отсутствующие прежние подключения сохранены.")
        if incompatible_profiles:
            message += (f" Не удалось перенести маршрутизацию профилей в Mihomo: {len(incompatible_profiles)}. "
                        "Доступные ранее маршруты сохранены.")
        if has_bittorrent_rule:
            message += " Для BitTorrent действуют общие правила профиля Mihomo."
        return message + "\nЭтапы: " + ", ".join(f"{key} {value:.2f} с" for key, value in timings.items()) + "."

    with clients.LOCK:
        old = manager.read()
        new = copy.deepcopy(old)
        subscriptions = new.setdefault("subscriptions", {})
        if name is None:
            sub = subscriptions.get(subscription_id)
            if sub is None:
                raise ValueError("Подписка не найдена.")
        else:
            if not name.strip() or len(name) > 80 or profile not in PROFILES or engine not in clients.NAMES:
                raise ValueError("Проверьте имя, движок и профиль запроса.")
            if any(item["url"] == url for item in subscriptions.values()):
                raise ValueError("Этот URL уже добавлен. Используйте обновление подписки.")
            sub = {"name": name.strip(), "url": url, "engine": engine, "profile": profile}
        engine = sub["engine"]
        if not clients.binary(engine):
            raise ValueError("Выбранный движок не установлен.")
        if _fetched is None:
            started = stage("Загрузка подписки по HTTPS")
            source, usage, happ_metadata = fetch(sub["url"], sub["profile"])
            elapsed("HTTPS", started)
            started = stage("Разбор списка серверов")
            _profile_groups = []
            incoming = parse_response(source, engine, profile_groups=_profile_groups, happ_metadata=happ_metadata,
                                      skipped=skipped)
            elapsed("разбор", started)
        else:
            incoming, usage, happ_metadata = _fetched
        parse_skipped = tuple(skipped)
        started = stage("Сопоставление серверов и проверка кандидатов")
        previous_nodes = [n for n in new["nodes"] if n.get("subscription") == subscription_id]
        previous_routes = {node["provider_profile_key"]: node["proxy"]["name"]
                           for node in previous_nodes if node.get("provider_profile_key")}
        physical_nodes = [node for node in previous_nodes if not node.get("provider_profile_key")]
        unique_sources = {}
        duplicates = 0
        for index, source in enumerate(incoming, 1):
            try:
                key = identity(source)
            except RECORD_ERRORS:
                skipped.append(index)
                continue
            if key in unique_sources:
                duplicates += 1
            else:
                unique_sources[key] = source
        # Several scenarios can embed the same outbound. Its own JSON record
        # supplies the server name regardless of the order in the response.
        standalone_names = {}
        for group in _profile_groups or ():
            if group["display"].get("standalone"):
                key = group["tag_keys"][0][1]
                standalone_names.setdefault(key, group["display"]["name"])
        for key, label in standalone_names.items():
            if key in unique_sources:
                unique_sources[key] = {**unique_sources[key], "name": label}
        incoming_keys = unique_sources.keys()
        labels = Counter(source_label(node["name"]).casefold() for node in unique_sources.values())
        previous_names = {node["proxy"]["name"] for node in previous_nodes}
        pinned = pinned_channels(previous_names)
        pinned.update(member.removeprefix("node:")
                      for group in new.get("balancers", {}).values() for member in group.get("members", ())
                      if member.startswith("node:") and member.removeprefix("node:") in previous_routes.values())
        overrides = new.get("balance_overrides", {})
        protected = pinned | {node["proxy"]["name"] for node in previous_nodes
                              if overrides.get(node["proxy"]["name"], node.get("balance", False))}
        missing_by_label = {}
        existing = {}
        for node in sorted(physical_nodes, key=lambda n: (bool(n.get("stale")), not n.get("balance", False))):
            key = node.get("source_key") or identity(provider_connection(node))
            existing.setdefault(key, node)
            if key not in incoming_keys and not node.get("replacement_for"):
                label = node.get("source_label") or source_label(
                    node["proxy"]["name"].removeprefix(sub.get("original_name", sub["name"]) + "-"))
                missing_by_label.setdefault(label.casefold(), []).append(node)
        used = {n["proxy"]["name"] for n in new["nodes"]} | {
            "DIRECT", "REJECT", "GLOBAL", "SELECTOR", "LOADBALANCE", "TRANSIT", "PASS", "COMPATIBLE",
        }
        retained = set()
        promoted_candidates = set()
        configs = {}
        accepted_keys = set()
        staged_replacement = False
        for key, source in unique_sources.items():
            node = existing.get(key)
            label = source_label(source["name"])
            matches = missing_by_label.get(label.casefold(), [])
            partial_match = bool(skipped or runtime_skipped or _verify_candidates)
            if partial_match:
                # A partial response cannot establish that an unmatched entry was removed.
                # Only reuse an older entry for the same service, even when import adds fields.
                endpoint = connection_endpoint(source)
                matches = [previous for previous in matches
                           if connection_endpoint(provider_connection(previous)) == endpoint]
            predecessor = matches[0] if len(matches) == 1 and labels[label.casefold()] == 1 else None
            if not partial_match and labels[label.casefold()] == 1 and source.get("uuid"):
                base = sub.get("original_name", sub["name"]) + "-" + label
                same_endpoint = []
                for previous in physical_nodes:
                    previous_name = previous["proxy"]["name"]
                    if (previous.get("replacement_for")
                            or (previous.get("source_key") or identity(provider_connection(previous))) in incoming_keys):
                        continue
                    if not re.fullmatch(re.escape(base) + r"(?:-\d+)?", previous_name, re.IGNORECASE):
                        continue
                    profile = provider_connection(previous)
                    if (normalized_server(profile["server"]) == normalized_server(source["server"])
                            and int(profile["port"]) == int(source["port"])
                            and str(profile.get("uuid", "")).lower() == str(source["uuid"]).lower()):
                        same_endpoint.append(previous)
                if len(same_endpoint) == 1:
                    predecessor = same_endpoint[0]
            if not partial_match and node is not None and predecessor is None:
                node.pop("replacement_for", None)
            promoted = None
            if predecessor is not None:
                previous_name = predecessor["proxy"]["name"]
                if (node is not None and node.get("replacement_for")
                        and node["proxy"]["name"] not in protected):
                    node["replacement_for"] = previous_name
                if node is None and previous_name not in protected:
                    node = predecessor
                elif (node is not None and node.get("replacement_for") == previous_name
                      and node["proxy"]["name"] not in protected
                      and clients.current(node) == clients.current(predecessor)
                      and node.get("tls_fingerprint") == predecessor.get("tls_fingerprint")
                      and replacement_matches(node, predecessor, source, key)
                      and replacement_ready(node)):
                    promoted = node["proxy"]["name"]
                    node = predecessor
            if node is not None:
                node_engine = clients.current(node)
                if node.get("source_key") == key:
                    node["source_label"] = label
                    node.pop("stale", None)
                    retained.add(node["proxy"]["name"])
                    accepted_keys.add(key)
                    continue
                candidate = copy.deepcopy(node)
            else:
                normalized = unique({**source, "name": sub["name"] + "-" + label}, used)
                candidate = {"proxy": normalized, "balance": False, "subscription": subscription_id,
                             "source_key": key}
                if predecessor is not None:
                    candidate["replacement_for"] = predecessor["proxy"]["name"]
                    if fingerprint := predecessor.get("tls_fingerprint"):
                        candidate["tls_fingerprint"] = fingerprint
                node_engine = clients.current(predecessor) if predecessor is not None else engine
            provider = {**source, "name": candidate["proxy"]["name"]}
            canonical, conflicts = refresh_connection(node or predecessor, provider)
            candidate.update(connection=canonical, client=node_engine, source_key=key, source_label=label)
            if same_connection(canonical, provider):
                candidate.pop("connection_provider", None)
            else:
                candidate["connection_provider"] = provider
            if conflicts:
                candidate["connection_conflicts"] = conflicts
            else:
                candidate.pop("connection_conflicts", None)
            candidate.pop("stale", None)
            try:
                if node_engine == "mihomo":
                    candidate["proxy"] = clients.convert(clients.effective_profile(candidate), node_engine)
                    if _verify_candidates:
                        clients.validate(node_engine, {"proxies": [candidate["proxy"]], "rules": ["MATCH,DIRECT"]})
                else:
                    previous_cfg = configs.get(node_engine, (None, None))[1]
                    path, cfg, port = clients.build_external(candidate, node_engine, cfg=previous_cfg)
                    if _verify_candidates:
                        clients.validate(node_engine, cfg)
                    configs[node_engine] = (path, cfg)
                    candidate.setdefault("client_ports", {})[node_engine] = port
                    candidate["proxy"] = {"name": canonical["name"], "type": "socks5",
                                          "server": "127.0.0.1", "port": port, "udp": canonical.get("udp", True)}
            except RECORD_ERRORS:
                runtime_skipped += 1
                if node is None:
                    used.discard(canonical["name"])
                continue
            accepted_keys.add(key)
            if promoted:
                promoted_candidates.add(promoted)
            if node is None:
                new["nodes"].append(candidate)
                staged_replacement |= predecessor is not None
            else:
                node.clear()
                node.update(candidate)
                retained.add(canonical["name"])
        accepted = len(accepted_keys)
        if not accepted:
            raise ValueError("Выбранный движок не поддерживает ни одного подключения из подписки.")
        partial = bool(skipped or runtime_skipped)
        if partial:
            retained.update(previous_names - promoted_candidates)
            if _profile_groups is not None:
                _profile_groups = [group for group in _profile_groups
                                   if all(key in accepted_keys for _, key in group["tag_keys"])]
        if _profile_groups is None:
            retained.update(previous_routes.values())
        elif route_groups := [group for group in _profile_groups if "happ_routing" in group
                              or group["source"].get("routing") or group["source"].get("dns")]:
            from vpn_happ_routing import compile_happ_profile, geo_sources
            from vpn_profile_config import compile_profile
            from vpn_profile_runtime import profile_omitted_rules, profile_proxy

            routing_header = happ_metadata.get("routing", {}).get("profile")
            compiled = []
            for group in route_groups:
                try:
                    if "happ_routing" in group:
                        model = compile_happ_profile(group["happ_routing"], group["happ_proxy"])
                    else:
                        model = compile_profile(group["source"])
                        # The Happ header can distribute the data used by the
                        # rules in each JSON profile without supplying its rules.
                        if model is not None and routing_header:
                            from vpn_profile_runtime import _geo_assets

                            sources = geo_sources(routing_header, _geo_assets(model), explicit_only=True)
                            if sources:
                                model["geo_sources"] = sources
                except ValueError:
                    model = None
                    incompatible_profiles.add(group["key"])
                if model is not None:
                    compiled.append((group, model))
                    has_bittorrent_rule |= "bittorrent" in profile_omitted_rules(model)
                elif name := previous_routes.get(group["key"]):
                    retained.add(name)
                    incompatible_profiles.add(group["key"])
            retained.update(_update_provider_routes(compiled, subscription_id, sub, new["nodes"], used, profile_proxy))
        removed = {n["proxy"]["name"] for n in previous_nodes} - retained
        referenced = removed & protected
        edited = removed & {n["proxy"]["name"] for n in physical_nodes
                            if n.get("connection_provider") and not n.get("replacement_for")}
        preserved = referenced | edited
        for node in previous_nodes:
            if node["proxy"]["name"] in preserved:
                node["stale"] = True
        removed -= preserved
        retire = []
        if removed:
            new["nodes"] = [n for n in new["nodes"] if n["proxy"]["name"] not in removed]
            for name in removed:
                new.get("balance_overrides", {}).pop(name, None)
            for node_engine, path in (("sing-box", clients.SB), ("xray", clients.XR)):
                if node_engine in configs:
                    _, cfg = configs[node_engine]
                elif path.exists():
                    cfg = json.loads(path.read_bytes())
                else:
                    continue
                cleaned = clients.without_bridges(node_engine, cfg, removed)
                if cleaned != cfg and cleaned.get("inbounds"):
                    configs[node_engine] = (path, cleaned)
                elif cleaned != cfg and cfg.get("inbounds") and clients.empty_bridge_config(cleaned):
                    retire.append((node_engine, path))
        sub["updated"] = datetime.now(timezone.utc).strftime("%Y-%m-%d %H:%M UTC")
        sub["usage"] = usage
        sub["usage_updated"] = sub["updated"]
        save_happ_metadata(sub, happ_metadata)
        if _profile_groups is not None:
            _update_provider_profiles(sub, _profile_groups, new["nodes"], subscription_id, partial=partial)
        subscriptions[subscription_id] = sub
        summary = f"Уникальных узлов: {accepted}. "
        duplicate_note = f"Дублей в ответе пропущено: {duplicates}. "
        if not partial and standalone_names:
            routes = {item["route"] for item in sub.get("provider_profiles", ()) if item.get("route")}
            if routes:
                # Reusing a server in multiple scenarios is intentional, not a skipped record.
                summary = f"Сценариев: {len(routes)}. Отдельных серверов: {len(standalone_names)}. "
                duplicate_note = ""
        elapsed("сопоставление и пробы", started)
        if not configs and old["nodes"] == new["nodes"]:
            started = stage("Сохранение данных подписки")
            if old != new:
                manager.put(manager.DB, new)
            elapsed("сохранение данных", started)
            pending = sum(bool(node.get("replacement_for")) for node in previous_nodes)
            return finish(f"Подписка обновлена. Список серверов не изменился. "
                          f"{summary}Кандидатов ожидают замены: {pending}.")
        started = stage("Проверка конфигурации VPN")
        from profile_scenario_store import model_revision
        previous_models = {node["proxy"]["name"]: (model_revision(node), node["proxy"])
                           for node in old["nodes"] if node.get("subscription") == subscription_id}
        changed_profiles = [node for node in new["nodes"] if node.get("subscription") == subscription_id
                            and node.get("provider_profile")
                            and previous_models.get(node["proxy"]["name"]) != (model_revision(node), node["proxy"])]
        try:
            for node_engine, (_, cfg) in configs.items():
                clients.validate(node_engine, cfg)
            clients.validate("mihomo", {"proxies": [n["proxy"] for n in new["nodes"]], "rules": ["MATCH,DIRECT"]})
        except ValueError:
            if _verify_candidates:
                raise
            elapsed("проверка конфигурации", started)
            # The normal path validates each full engine configuration once.
            # On rejection retry the same response with isolated candidate checks before writing anything.
            return refresh(subscription_id, *requested, before_apply=before_apply, report=report,
                           _fetched=(incoming, usage, happ_metadata), _timings=timings, _profile_groups=_profile_groups,
                           _skipped=parse_skipped, _verify_candidates=True)
        elapsed("проверка конфигурации", started)
        if before_apply:
            if report:
                report("Подготовка снимка для отката")
            before_apply()
        started = stage("Применение конфигурации VPN")
        applied = []
        try:
            for node_engine, (path, cfg) in configs.items():
                previous = path.read_bytes() if path.exists() else None
                if previous and json.loads(previous) == cfg:
                    continue
                applied.append((node_engine, path, previous))
                write(path, json.dumps(cfg).encode(), 0o600)
                if node_engine != "sing-box" or not clients.reload_sb():
                    clients.ensure_runtime(node_engine, force=True)
            if changed_profiles:
                from vpn_profile_runtime import apply_profile_updates
                apply_profile_updates(new, changed_profiles)
            manager.save(new)
            if old["nodes"] != new["nodes"]:
                manager.sync()
            for node_engine, path in retire:
                applied.append((node_engine, path, path.read_bytes()))
                clients.remove_unused(removed, only=node_engine)
        except Exception:
            for _, path, previous in reversed(applied):
                if previous is None:
                    path.unlink(missing_ok=True)
                else:
                    write(path, previous, 0o600)
            manager.save(old)
            for node_engine, _, _ in applied:
                if node_engine != "sing-box" or not clients.reload_sb():
                    clients.ensure_runtime(node_engine)
            manager.sync()
            raise ValueError("Не удалось применить обновление подписки.") from None
        elapsed("применение", started)
        if staged_replacement and _fetched is None:
            try:
                return refresh(subscription_id, before_apply=before_apply, report=report,
                               _fetched=(incoming, usage, happ_metadata), _timings=timings, _profile_groups=_profile_groups,
                               _skipped=parse_skipped, _verify_candidates=_verify_candidates)
            except (OSError, ValueError):
                pass  # The first pass has already saved the working channels and inactive candidates.
        pending = sum(bool(node.get("replacement_for")) for node in new["nodes"]
                      if node.get("subscription") == subscription_id)
        return finish(f"Подписка обновлена. {summary}"
                f"Удалено записей: {len(removed)}. {duplicate_note}"
                f"Сохранено активных или привязанных каналов: {len(referenced)}. Кандидатов ожидают замены: {pending}.")


def save_happ_metadata(sub, metadata):
    # Routing definitions are held by provider_profiles / the compiled routes.
    visible = {key: value for key, value in metadata.items() if key != "routing"}
    if route := metadata.get("routing"):
        visible["routing-action"] = route["action"]
    if visible:
        sub["happ_metadata"] = visible
    else:
        sub.pop("happ_metadata", None)


def refresh_usage(subscription_id, *, automatic=False, commit_lock=None, include_profiles=False):
    """Update provider metadata without touching nodes, routes, or VPN clients."""
    with clients.LOCK:
        sub = manager.read().get("subscriptions", {}).get(subscription_id)
        if sub is None:
            raise ValueError("Подписка не найдена.")
        if automatic and usage_interval(sub) == 0:
            return False, None
        url, profile = sub["url"], sub["profile"]
        engine = sub.get("engine")
    text, usage, happ_metadata = fetch(url, profile, info_only=not include_profiles)
    groups = []
    skipped = []
    if include_profiles:
        parse_response(text, engine, profile_groups=groups, happ_metadata=happ_metadata, skipped=skipped)
    with (commit_lock if commit_lock is not None else nullcontext()), clients.LOCK:
        db = manager.read()
        sub = db.get("subscriptions", {}).get(subscription_id)
        if (sub is None or (sub["url"], sub["profile"]) != (url, profile)
                or (include_profiles and sub.get("engine") != engine)):
            raise ValueError("Подписка изменилась во время обновления данных.")
        if automatic and usage_interval(sub) == 0:
            return False, None
        if include_profiles and not skipped:
            _update_provider_profiles(sub, groups, db["nodes"], subscription_id)
            save_happ_metadata(sub, happ_metadata)
        sub["usage"] = usage
        sub["usage_updated"] = datetime.now(timezone.utc).strftime("%Y-%m-%d %H:%M UTC")
        manager.put(manager.DB, db)
    return True, usage


def refresh_info(subscription_id, *, automatic=False, commit_lock=None, include_profiles=False):
    refreshed, usage = refresh_usage(subscription_id, automatic=automatic, commit_lock=commit_lock,
                                     include_profiles=include_profiles)
    if not refreshed:
        return "Автообновление данных подписки отключено."
    return "Данные подписки обновлены." if usage else "Провайдер не передал лимит и срок действия."


def edit_subscription(sid, name, url, profile, interval=None):
    name, url = name.strip(), url.strip()
    if not name or len(name) > 80 or any(ord(char) < 32 for char in name) or profile not in PROFILES:
        raise ValueError("Проверьте имя и профиль запроса.")
    if interval is not None and (not re.fullmatch(r"[0-9]{1,5}", interval)
                                 or int(interval) > MAX_USAGE_INTERVAL):
        raise ValueError("Интервал обновления данных должен быть от 0 до 10080 минут.")
    with clients.LOCK:
        db = manager.read()
        subscriptions = db.get("subscriptions", {})
        sub = subscriptions.get(sid)
        if sub is None:
            raise ValueError("Подписка не найдена.")
        url_changed = bool(url and url != sub["url"])
        if url_changed:
            if any(key != sid and item["url"] == url for key, item in subscriptions.items()):
                raise ValueError("Этот URL уже добавлен. Используйте обновление подписки.")
            subscription_target(url)
            sub["url"] = url
        if url_changed or profile != sub.get("profile"):
            sub.pop("happ_metadata", None)
            sub.pop("usage", None)
            sub.pop("usage_updated", None)
            sub.pop("provider_profiles", None)
        sub.setdefault("original_name", sub["name"])
        sub.update(name=name, profile=profile)
        if interval is not None:
            sub["usage_interval"] = int(interval)
        manager.save(db)
    return "Настройки подписки сохранены."


def handle(action, data, *, before_apply=None, report=None):
    def field(name, default=""):
        return data.get(name, [default])[0].strip()
    if action == "subscription_add":
        return refresh(uuid.uuid4().hex, field("name"), field("url"), field("client"), field("profile"))
    if action == "subscription_refresh":
        return refresh(field("subscription"), before_apply=before_apply, report=report)
    if action == "subscription_edit":
        return edit_subscription(field("subscription"), field("name"), field("url"), field("profile"),
                                 field("usage_interval") if "usage_interval" in data else None)
    if action == "subscription_scenario_save":
        from vpn_provider_scenario import save
        return save(field("channel"), field("payload"))
    if action == "subscription_info_refresh":
        return refresh_info(field("subscription"), automatic=field("automatic") == "1",
                            include_profiles=field("profiles") == "1")
    if action == "subscription_automation":
        sid = field("subscription")
        limits = {"refresh": (5, 10080), "target": (1, 32), "traffic_factor": (0, 1000)}
        settings = {"enabled": field("enabled") == "1"}
        for key, (minimum, maximum) in limits.items():
            try:
                value = int(field(key, "0"))
            except ValueError:
                value = -1
            if not minimum <= value <= maximum or (key == "traffic_factor" and value == 1):
                raise ValueError("Проверьте диапазоны настроек автобалансировки.")
            settings[key] = value
        with clients.LOCK:
            db = manager.read()
            sub = db.get("subscriptions", {}).get(sid)
            if sub is None:
                raise ValueError("Подписка не найдена.")
            nodes = [node for node in db["nodes"] if node.get("subscription") == sid]
            old = sub.get("automation", {})
            choices = {
                "excluded_nodes": {node["proxy"]["name"] for node in nodes},
                "excluded_protocols": {node_protocol(node) for node in nodes},
            }
            settings["excluded_countries"] = sorted({code for code in data.get("excluded_countries", [])
                                                       if re.fullmatch(r"[A-Z]{2}", code)})
            for key, allowed in choices.items():
                settings[key] = sorted(set(data.get(key, [])) & (allowed | set(old.get(key, ()))))
            sub["automation"] = settings
            manager.put(manager.DB, db)
        return "Настройки автобалансировки сохранены."
    if action == "subscription_delete":
        with clients.LOCK:
            count = manager.delete_many(subscription=field("subscription"),
                                        destination=field("replacement_route"))
        return f"Подписка удалена. Удалено соединений: {count}."
    raise ValueError("Неизвестное действие подписки.")


def navigation(subscriptions):
    links = [
        f'<a href="/?tab=vpn&amp;view=subscriptions" {"class=active aria-current=page" if subscriptions else ""}>{_ui("Подписки")}</a>',
        f'<a href="/?tab=vpn&amp;view=connections" {"class=active aria-current=page" if not subscriptions else ""}>{_ui("Соединения")}</a>',
    ]
    return ('<nav class="unified-tabs vpn-subnav" aria-label="VPN">' + ''.join(links) +
            f'</nav><style>body .unified-main .unified-tabs.vpn-subnav{{display:grid;grid-template-columns:repeat({len(links)},minmax(0,1fr))}}'
            '.vpn-subnav a{text-align:center}'
            '</style>')



def usage_snapshot():
    return {"subscriptions": {sid: usage_html(sub.get("usage"))
                              for sid, sub in manager.read().get("subscriptions", {}).items()}}


def node_host(node):
    return str((node.get("connection") or {}).get("server") or node["proxy"].get("server", "")).strip("[]")


def node_protocol(node):
    proxy = node["proxy"]
    return str((node.get("connection") or {}).get("type") or proxy.get("type", "")).lower()


def connection_details(node):
    profile = node.get("connection") or node["proxy"]
    protocol = node_protocol(node)
    outbound = profile.get("xray_outbound") or {}
    stream = outbound.get("streamSettings") or {}
    transport = stream.get("network") or profile.get("network") or profile.get("proto")
    if not transport and protocol in {"vless", "vmess", "trojan"}:
        transport = "TCP"
    transport = str(transport).upper() if transport else ""
    ws = profile.get("ws-opts")
    if transport == "RAW":
        transport = "TCP"
    elif transport in {"HTTPUPGRADE", "HTTP-UPGRADE"} or (
            transport == "WS" and isinstance(ws, dict) and ws.get("v2ray-http-upgrade") is True):
        transport = "HTTPUpgrade"
    security = stream.get("security")
    if not security:
        security = "REALITY" if profile.get("reality-opts") else "TLS" if profile.get("tls") else ""
    if str(security).lower() == "none":
        security = ""
    return tuple(value for value in (protocol.upper(), transport, str(security).upper()) if value)


def automation_dialog(sid, sub, nodes):
    from vpn_geoip import countries
    e = lambda value: html.escape(str(value), quote=True)
    auto = sub.get("automation", {})
    enabled = bool(auto.get("enabled"))
    suggested_hours = sub.get("happ_metadata", {}).get("profile-update-interval")
    default_refresh = suggested_hours * 60 if type(suggested_hours) is int and 1 <= suggested_hours <= 168 else 60
    fields = "".join(
        f'<label>{_ui(label)}<input type="number" name="{key}" min="{minimum}" max="{maximum}" value="{e(auto.get(key, default))}" required></label>'
        for key, label, minimum, maximum, default in (
            ("refresh", "Обновлять каждые, мин", 5, 10080, default_refresh),
            ("target", "Серверов в балансе", 1, 32, 3),
            ("traffic_factor", "Трафик меньше лидера в N раз (0 — выкл.)", 0, 1000, 0)))
    country_codes = set(countries([node_host(node) for node in nodes]).values()) - {""}

    def filters(key, title, values, label=str):
        selected = set(auto.get(key, ()))
        items = "".join(
            f'<label><input type="checkbox" name="{key}" value="{e(value)}"{" checked" if value in selected else ""}> {e(label(value))}</label>'
            for value in sorted(set(values) | selected) if value)
        return f'<details class="vpn-auto-exclusions"><summary>{_ui(title)}</summary>{items or _ui("Нет доступных вариантов")}</details>'

    exclusions = (
        filters("excluded_countries", "Страны", country_codes,
                lambda code: "".join(chr(0x1f1e6 + ord(letter) - ord("A")) for letter in code) + " " + code)
        + filters("excluded_protocols", "Протоколы", (node_protocol(node) for node in nodes))
        + filters("excluded_nodes", "Серверы", (node["proxy"]["name"] for node in nodes))
    )
    return (f'<dialog class="vpn-auto-dialog" id="vpn-auto-{e(sid)}">'
            f'<h2>{_ui("Автобалансировка")}: {e(sub["name"])}</h2>'
            f'<form method="post" action="/action"><input type="hidden" name="action" value="subscription_automation">'
            f'<input type="hidden" name="subscription" value="{e(sid)}">'
            f'<input type="hidden" name="enabled" value="{"1" if enabled else "0"}">'
            f'<div class="vpn-auto-fields">{fields}</div>'
            f'<p>{_ui("Выбытие после 6 неудачных проверок подряд или по объёму трафика за 5 минут.")}</p>'
            f'<fieldset><legend>{_ui("Исключить из автобалансировки")}</legend>{exclusions}</fieldset>'
            '<div class="vpn-auto-actions">'
            f'<button type="button" class="vpn-auto-toggle" data-vpn-auto-toggle data-toggle-on="{"1" if enabled else "0"}" aria-pressed="{str(enabled).lower()}">'
            f'{_ui("Включено" if enabled else "Отключено")}</button>'
            f'<button type="submit">{_ui("Сохранить")}</button>'
            f'<button type="button" data-vpn-auto-close>{_ui("Отмена")}</button>'
            '</div></form></dialog>')


def render_subscription_rules(details):
    """Render saved provider and compiled routing metadata for an expanded dialog."""
    e = lambda value: html.escape(str(value), quote=True)
    if not details:
        return f'<p class="hint">{_ui("Нет сохранённых правил и данных GeoDAT.")}</p>'

    def rule_fields(rule):
        fields = []
        for key, value in rule.items():
            text = value if isinstance(value, str) else json.dumps(value, ensure_ascii=False)
            fields.append(f'<dt><code>{e(key)}</code></dt><dd><code>{e(text)}</code></dd>')
        return '<dl>' + ''.join(fields) + '</dl>'

    def code_list(values, ordered=True):
        tag = 'ol' if ordered else 'ul'
        return f'<{tag}>' + ''.join(f'<li><code>{e(value)}</code></li>' for value in values) + f'</{tag}>'

    def section(title, content):
        return f'<section><h3>{_ui(title)}</h3>{content}</section>'

    def asset_row(asset):
        size = format_bytes(asset['size']) if asset['size'] is not None else _ui('В кэше файла нет')
        used = _ui('Требуется для профиля' if asset['used'] else 'Не требуется для профиля')
        links = []
        for field, label in (('url', 'Источник'), ('mirror', 'Зеркало')):
            url = asset.get(field)
            if isinstance(url, str) and url.startswith('https://'):
                links.append(f'<dt>{_ui(label)}</dt><dd><a href="{e(url)}" target="_blank"'
                             f' rel="noopener noreferrer">{e(url)}</a></dd>')
        actions = '<dl>' + ''.join(links) + '</dl>' if links else ''
        return (f'<li><code>{e(asset["name"])}</code> <small>{e(size)} · {e(used)}</small>'
                f'{actions}</li>')

    profiles = []
    for profile in details:
        state = profile['state']
        status = _ui('Настроено в Mihomo' if state == 'applied' else 'Не настроено в Mihomo')
        source = profile['provider_rules']
        if source is None:
            provider = f'<p class="hint">{_ui("Правила провайдера появятся после обновления подписки.")}</p>'
        elif not source:
            provider = f'<p class="hint">{_ui("Провайдер не передал правила.")}</p>'
        else:
            provider = '<ol>' + ''.join(f'<li>{rule_fields(rule)}</li>' for rule in source) + '</ol>'
        blocks = [section('Правила провайдера', provider)]
        if profile['effective_rules']:
            blocks.append(section('Правила Mihomo', code_list(profile['effective_rules'])))
        if dns_rules := profile.get('dns_rules'):
            dns = []
            for rule in dns_rules:
                domains = f'<code>{e(", ".join(rule["domains"]))}</code>' if rule['domains'] else e(_ui('По умолчанию'))
                dns.append(f'<li>{domains} → <code>{e(", ".join(rule["servers"]))}</code></li>')
            blocks.append(section('Правила DNS', '<ul>' + ''.join(dns) + '</ul>'))
        if profile['omitted_rules']:
            blocks.append(section('Пропущенные правила', code_list(profile['omitted_rules'], ordered=False)))
        if profile['assets']:
            assets = '<ul class="vpn-inspection-assets">' + ''.join(asset_row(asset) for asset in profile['assets']) + '</ul>'
            blocks.append(section('GeoDAT', assets))
        profiles.append(
            f'<details class="vpn-inspection-profile"><summary><strong>{e(profile["name"])}</strong>'
            f'<small>{e(status)}</small></summary>{"".join(blocks)}</details>'
        )
    return ''.join(profiles)


def render_happ_metadata(metadata):
    rows = []
    for key, title in (
        ("profile-title", "Название у провайдера"), ("announce", "Объявление провайдера"),
        ("profile-update-interval", "Интервал обновления провайдера, ч"),
        ("profile-web-page-url", "Страница подписки"), ("support-url", "Поддержка провайдера"),
        ("announce-url", "Страница объявления"),
    ):
        value = metadata.get(key)
        if value is None:
            continue
        escaped = html.escape(str(value), quote=True)
        if key.endswith("-url") and str(value).startswith("https://"):
            escaped = f'<a href="{escaped}" target="_blank" rel="noopener noreferrer">{_ui(title)}</a>'
        else:
            escaped = f'<strong>{_ui(title)}</strong> {escaped}'
        rows.append(f"<li>{escaped}</li>")
    return ('<details class="vpn-subscription-inspection"><summary>' + _ui("Данные провайдера") + '</summary><ul>'
            + ''.join(rows) + '</ul></details>') if rows else ""


def edit_dialog(sid, sub):
    e = lambda value: html.escape(str(value), quote=True)
    metadata = render_happ_metadata(sub.get("happ_metadata", {}))
    options = "".join(
        f'<option value="{key}" {"selected" if key == sub["profile"] else ""}>{_ui(label)}</option>'
        for key, label in PROFILES.items())
    return (
        f'<dialog class="vpn-auto-dialog" id="vpn-edit-sub-{e(sid)}">'
        f'<h2>{_ui("Редактировать подписку")}</h2>'
        '<form method="post" action="/action"><input type="hidden" name="action" value="subscription_edit">'
        f'<input type="hidden" name="subscription" value="{e(sid)}">'
        f'<div class="vpn-auto-fields"><label>{_ui("Имя")}<input name="name" maxlength="80" value="{e(sub["name"])}" required></label>'
        f'<label>{_ui("Профиль запроса")}<select name="profile">{options}</select></label>'
        f'<label class="vpn-subscription-wide">{_ui("HTTPS-адрес")}<input name="url" type="url"'
        f' autocomplete="off" spellcheck="false" maxlength="4096" value="{e(sub["url"])}" required></label>'
        f'<label class="vpn-subscription-wide">{_ui("Обновлять трафик и срок, мин (0 — отключено)")}'
        f'<input name="usage_interval" type="number" min="0" max="{MAX_USAGE_INTERVAL}"'
        f' value="{e(usage_interval(sub))}" required></label></div>'
        f'{metadata}'
        f'<details class="vpn-subscription-inspection" data-vpn-inspection="{e(sid)}">'
        f'<summary>{_ui("Сценарии подписки")}</summary><div data-vpn-inspection-content>'
        f'<p class="hint" role="status">{_ui("Загрузка…")}</p></div></details>'
        f'<div class="vpn-auto-actions"><button type="submit">{_ui("Сохранить")}</button>'
        f'<button type="button" data-vpn-auto-close>{_ui("Отмена")}</button></div></form></dialog>')


def add_subscription_controls():
    options = "".join(f'<option value="{key}" {"selected" if key == "mihomo" else ""}>{label}</option>' for key, label in clients.NAMES.items()
                      if clients.binary(key))
    profiles = "".join(f'<option value="{key}">{_ui(label)}</option>' for key, label in PROFILES.items())
    title = _ui("Добавить подписку")
    return (
        '<div class="vpn-subscription-add">'
        f'<button type="button" data-vpn-sub-add aria-haspopup="dialog" aria-controls="vpn-add-sub">{title}</button>'
        '<dialog class="vpn-auto-dialog" id="vpn-add-sub" aria-labelledby="vpn-add-sub-title">'
        f'<h2 id="vpn-add-sub-title">{title}</h2>'
        '<form class="vpn-subscription-form" method="post" action="/action">'
        '<input type="hidden" name="action" value="subscription_add">'
        '<div class="vpn-auto-fields">'
        f'<label class="vpn-subscription-wide">{_ui("Имя")}<input name="name" maxlength="80" required autofocus></label>'
        f'<label class="vpn-subscription-wide">{_ui("HTTPS-адрес")}<input name="url" type="url"'
        ' autocomplete="off" spellcheck="false" maxlength="4096" required></label>'
        f'<label>{_ui("Движок")}<select name="client">{options}</select></label>'
        f'<label>{_ui("Профиль запроса")}<select name="profile">{profiles}</select></label></div>'
        f'<div class="vpn-auto-actions"><button type="submit">{_ui("Добавить")}</button>'
        f'<button type="button" data-vpn-auto-close>{_ui("Отмена")}</button></div></form></dialog></div>'
    )


def render(*, wizard=False, snapshot=None):
    escape = html.escape
    snapshot = manager.render_snapshot() if snapshot is None else snapshot
    db = snapshot.db
    groups = {}
    dialogs = []
    for sid, sub in db.get("subscriptions", {}).items():
        dialogs.append(automation_dialog(sid, sub, [node for node in db["nodes"] if node.get("subscription") == sid]))
        dialogs.append(edit_dialog(sid, sub))
        groups[sid] = (sub["name"],
                     f'<small class="vpn-group-meta" title="{escape(sub.get("updated", "—"), quote=True)}">'
                     f'{escape(clients.NAMES[sub["engine"]])} · {escape(_ui(PROFILES[sub["profile"]]))}</small>'
                     f'{usage_html(sub.get("usage"))}',
                     f'<form method="post" action="/action"><input type="hidden" name="action" value="subscription_refresh">'
                     f'<input type="hidden" name="subscription" value="{escape(sid, quote=True)}">'
                     f'<button type="submit" title="{escape(_ui("Обновить подписку"), quote=True)}">{_ui("Обновить")}</button></form>'
                     f'<button type="button" data-vpn-sub-edit="{escape(sid, quote=True)}">{_ui("Изменить")}</button>'
                     f'<button type="button" data-vpn-auto-open="{escape(sid, quote=True)}" title="{escape(_ui("Автобалансировка"), quote=True)}">{_ui("Балансировка")}</button>',
                     ''.join((_ui('<form class="vpn-group-delete" method="post" action="/action" onsubmit="return confirm(\'Удалить подписку и все её соединения?\')"><input type="hidden" name="action" value="subscription_delete"><input type="hidden" name="subscription" value="'), f'{escape(sid)}', _ui('"><button type="submit">Удалить</button></form>'))), '')
    assets = _ui('''<style>
body .vpn-auto-dialog{width:min(560px,calc(100vw - 36px));max-height:calc(100vh - 40px);overflow:auto;box-sizing:border-box;padding:22px;background:var(--ui-surface,#171e2b);color:var(--ui-text,#f4f7ff);border:1px solid var(--ui-border,#344056);border-radius:12px}
body .vpn-auto-dialog::backdrop{background:rgba(0,0,0,.7)}
body .vpn-auto-dialog h2{margin:0 0 18px;font-size:20px}
body .vpn-auto-fields{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:14px}
body .vpn-auto-fields label{display:grid;gap:6px;min-width:0;font-size:14px}
body .vpn-auto-fields :is(input,select){width:100%;height:40px;margin:0}
body .vpn-auto-fields .vpn-subscription-wide{grid-column:1/-1}
@media(max-width:500px){body .vpn-subscription-form .vpn-auto-fields{grid-template-columns:minmax(0,1fr)}}
.vpn-subscription-form .quick-vpn-status{margin:12px 0 0;overflow-wrap:anywhere}
.vpn-subscription-form .quick-vpn-status[role=alert]{color:#ff9b9b}
.vpn-auto-exclusions{margin:.5rem 0}
.vpn-auto-exclusions label{display:flex;align-items:center;gap:.45rem;margin:.35rem 0}
.vpn-auto-exclusions[open]{max-height:12rem;overflow:auto}
.vpn-auto-exclusions input[type=checkbox]{width:auto;height:auto}
body .vpn-auto-actions{display:flex;justify-content:flex-end;gap:8px;flex-wrap:wrap;margin-top:20px}
body .vpn-auto-actions button{min-height:40px;margin:0;padding:8px 12px;white-space:nowrap}
body .vpn-auto-toggle[data-toggle-on="1"]{background:#128038;border-color:#128038;color:#fff;font-weight:700}
body .vpn-auto-toggle[data-toggle-on="0"]{background:#c62828;border-color:#c62828;color:#fff;font-weight:700}
.vpn-subscription-inspection{margin-top:16px;border:1px solid var(--ui-border);border-radius:8px;padding:8px 10px}
.vpn-subscription-inspection summary{cursor:pointer;overflow-wrap:anywhere}
.vpn-subscription-inspection>summary{font-weight:700}
.vpn-subscription-inspection>ul{margin:8px 0 0;padding-inline-start:1.55em;overflow-wrap:anywhere}
.vpn-inspection-profile{margin-top:8px;padding-top:8px;border-top:1px solid var(--ui-border)}
.vpn-inspection-profile summary small{margin-inline-start:.6em;color:var(--ui-muted);white-space:nowrap}
.vpn-inspection-profile section{margin-top:12px}
.vpn-inspection-profile h3{margin:0 0 6px;font-size:14px}
.vpn-inspection-profile :is(ul,ol){margin:0;padding-inline-start:1.55em}
.vpn-inspection-profile li{padding-block:3px;overflow-wrap:anywhere}
.vpn-inspection-profile dl{display:grid;grid-template-columns:minmax(0,8em) minmax(0,1fr);gap:3px 8px;margin:0}
.vpn-inspection-profile dd{margin:0;min-width:0}
.vpn-inspection-profile dt,.vpn-inspection-assets small{color:var(--ui-muted)}
.vpn-inspection-assets dl{margin-top:4px}
</style><script>
document.addEventListener('click',event=>{
 const add=event.target.closest('[data-vpn-sub-add]');
 if(add){document.getElementById(add.getAttribute('aria-controls')).showModal();return;}
 const edit=event.target.closest('[data-vpn-sub-edit]');
 if(edit){document.getElementById('vpn-edit-sub-'+edit.dataset.vpnSubEdit)?.showModal();return;}
 const open=event.target.closest('[data-vpn-auto-open]');
 if(open){document.getElementById('vpn-auto-'+open.dataset.vpnAutoOpen)?.showModal();return;}
 const close=event.target.closest('[data-vpn-auto-close]');
 if(close){close.closest('dialog')?.close();return;}
 const toggle=event.target.closest('[data-vpn-auto-toggle]');
 if(toggle){const field=toggle.form.elements.enabled;const on=field.value!=='1';field.value=on?'1':'0';toggle.dataset.toggleOn=field.value;toggle.setAttribute('aria-pressed',String(on));toggle.textContent=on?window.uiText('Включено'):window.uiText('Отключено');}
});
document.addEventListener('toggle',async event=>{
 const rules=event.target;
 if(!rules.matches?.('[data-vpn-inspection]')||!rules.open||rules.dataset.vpnInspectionState)return;
 const output=rules.querySelector('[data-vpn-inspection-content]');
 const status=output.querySelector('[role="status"]');
 rules.dataset.vpnInspectionState='loading';
 status.textContent=window.uiText('Загрузка…');
 output.setAttribute('aria-busy','true');
 try{
  const query=new URLSearchParams({subscription:rules.dataset.vpnInspection});
  const response=await fetch('/api/subscription-rules?'+query,{cache:'no-store'});
  if(!response.ok)throw Error();
  const data=await response.json();
  if(typeof data.html!=='string')throw Error();
  output.innerHTML=data.html;
  rules.dataset.vpnInspectionState='loaded';
 }catch(error){
  status.textContent=window.uiText('Не удалось загрузить правила подписки.');
  delete rules.dataset.vpnInspectionState;
 }finally{
  output.removeAttribute('aria-busy');
 }
},true);
document.addEventListener('DOMContentLoaded',()=>{
 let pending=false;
 async function updateSubscriptionUsage(){if(pending)return;pending=true;try{
  const response=await fetch('/api/subscription-usage',{cache:'no-store'});
  if(!response.ok)return;const data=await response.json();
  for(const [sid,markup] of Object.entries(data.subscriptions||{})){
   const group=[...document.querySelectorAll('[data-vpn-group]')].find(item=>item.dataset.vpnGroup===sid);
   const current=group?.querySelector('[data-vpn-usage]');if(!current)continue;
   const template=document.createElement('template');template.innerHTML=markup;
   const next=template.content.firstElementChild;
   if(next?.matches('[data-vpn-usage]')&&next.outerHTML!==current.outerHTML)current.replaceWith(next);
  }
 }catch(error){}finally{pending=false;}}
 const timer=setInterval(updateSubscriptionUsage,30000);
 window.addEventListener('pagehide',()=>clearInterval(timer),{once:true});
});
</script>''')
    nav = "" if wizard else navigation(True)
    table = manager.render(nav, subscription_controls=add_subscription_controls(), subscription_groups=groups, snapshot=snapshot)
    return table + ''.join(dialogs) + assets
