import sys
import unittest
from pathlib import Path


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
from vpn_xray_outbound import parse_mihomo_outbound, vless_transport


UUID = "de305d54-75b4-431b-adb2-eb6b9e546014"
SERVER = {"address": "vpn.example", "port": 443}


class XrayOutboundTests(unittest.TestCase):
    def test_vless_raw_and_tcp_preserve_no_header_and_accept_security_settings(self):
        for settings in (None, {}, {"header": None}, {"header": {"type": "none"}}):
            with self.subTest(settings=settings):
                self.assertEqual(vless_transport({
                    "network": "raw", "rawSettings": settings,
                    "security": "reality", "realitySettings": {"serverName": "tls.example"},
                }), {"network": "tcp"})
        self.assertEqual(vless_transport({}), {"network": "tcp"})

    def test_vless_translates_websocket_grpc_and_simple_xhttp(self):
        websocket = vless_transport({
            "network": "ws", "security": "tls", "tlsSettings": {"serverName": "tls.example"},
            "wsSettings": {"path": "/ws", "host": "ws.example", "headers": {"X-Example": "present"}},
        })
        self.assertEqual(websocket, {"network": "ws", "ws-opts": {
            "path": "/ws", "headers": {"Host": "ws.example", "X-Example": "present"},
        }})
        grpc = vless_transport({"network": "grpc", "grpcSettings": {"serviceName": "service", "multiMode": False}})
        self.assertEqual(grpc, {"network": "grpc", "grpc-opts": {"grpc-service-name": "service"}})
        xhttp = vless_transport({"network": "xhttp", "xhttpSettings": {
            "path": "/app", "host": "cdn.example", "mode": "stream-up",
            "headers": {"X-Ignored": "overridden"}, "extra": {"headers": {"X-Example": "present"}},
        }})
        self.assertEqual(xhttp, {"network": "xhttp", "xhttp-opts": {
            "path": "/app", "host": "cdn.example", "mode": "stream-up", "headers": {"X-Example": "present"},
        }})
        self.assertEqual(vless_transport({"network": "xhttp"}),
                         {"network": "xhttp", "xhttp-opts": {"path": "/", "mode": "auto"}})

    def test_vless_rejects_transport_options_without_a_portable_mapping(self):
        for stream in (
            {"network": "raw", "rawSettings": {"header": {"type": "http"}}},
            {"network": "ws", "security": "reality"},
            {"network": "ws", "tcpSettings": {}},
            {"network": "ws", "wsSettings": {"headers": {"X-Name": "x", "x-name": "y"}}},
            {"network": "grpc", "grpcSettings": {"multiMode": True}},
            {"network": "xhttp", "xhttpSettings": {"mode": "unsupported"}},
            {"network": "xhttp", "xhttpSettings": {"headers": {"Host": "wrong.example"}}},
            {"network": "xhttp", "xhttpSettings": {"extra": {"downloadSettings": {"address": "other.example"}}}},
        ):
            with self.subTest(stream=stream):
                with self.assertRaises(ValueError):
                    vless_transport(stream)

    def test_imports_flat_and_legacy_shadowsocks_and_normalizes_cipher_alias(self):
        settings = {**SERVER, "method": "chacha20-poly1305", "password": "example"}
        expected = {"name": "Node", "type": "ss", "server": "vpn.example", "port": 443,
                    "cipher": "chacha20-ietf-poly1305", "password": "example", "udp": True}
        for representation in (settings, {"servers": [settings]}):
            with self.subTest(representation=representation):
                result = parse_mihomo_outbound({"protocol": "shadowsocks", "settings": representation}, "Node")
                self.assertEqual(result, expected)

    def test_converts_trojan_tls_settings_without_changing_transport(self):
        node = parse_mihomo_outbound({
            "protocol": "trojan", "settings": {"servers": [{**SERVER, "password": "test"}]},
            "streamSettings": {
                "network": "raw", "rawSettings": {"header": {"type": "none"}}, "security": "tls",
                "tlsSettings": {"serverName": "tls.example", "fingerprint": "chrome",
                                "alpn": ["h2", "http/1.1"], "allowInsecure": False},
            },
        }, "Node")
        self.assertEqual(node, {"name": "Node", "type": "trojan", "server": "vpn.example", "port": 443,
                                "password": "test", "network": "tcp", "sni": "tls.example",
                                "client-fingerprint": "chrome", "alpn": ["h2", "http/1.1"],
                                "skip-cert-verify": False, "udp": True})

    def test_converts_legacy_vmess_over_websocket(self):
        node = parse_mihomo_outbound({
            "protocol": "vmess", "settings": {"vnext": [{**SERVER, "users": [{"id": UUID, "security": "auto"}]}]},
            "streamSettings": {
                "network": "ws", "security": "tls", "tlsSettings": {"serverName": "tls.example"},
                "wsSettings": {"path": "/app", "host": "ws.example",
                               "headers": {"X-Example": "present", "host": "overridden.example"}},
            },
        }, "Node")
        self.assertEqual(node, {"name": "Node", "type": "vmess", "server": "vpn.example", "port": 443,
                                "uuid": UUID, "alterId": 0, "cipher": "auto", "udp": True,
                                "network": "ws", "tls": True, "servername": "tls.example",
                                "ws-opts": {"path": "/app", "headers": {"X-Example": "present", "Host": "ws.example"}}})

    def test_converts_flat_vmess_over_grpc_and_socks_auth_optional(self):
        vmess = parse_mihomo_outbound({
            "protocol": "vmess", "settings": {**SERVER, "id": UUID},
            "streamSettings": {"network": "grpc", "security": "tls", "grpcSettings": {"serviceName": "service"}},
        }, "Node")
        self.assertEqual(vmess["grpc-opts"], {"grpc-service-name": "service"})
        for settings in ({**SERVER, "user": "proxy", "pass": "password"},
                         {"servers": [{**SERVER, "users": [{"user": "proxy", "pass": "password"}]}]}):
            with self.subTest(settings=settings):
                socks = parse_mihomo_outbound({"protocol": "socks", "settings": settings}, "Node")
                self.assertEqual((socks["type"], socks["username"], socks["password"]), ("socks5", "proxy", "password"))
        guest = parse_mihomo_outbound({"protocol": "socks", "settings": SERVER}, "Node")
        self.assertNotIn("username", guest)
        self.assertNotIn("password", guest)

    def test_rejects_settings_with_no_portable_equivalent_or_malformed_values(self):
        base = {"protocol": "vmess", "settings": {**SERVER, "id": UUID}}
        cases = [
            ({**base, "proxySettings": {"tag": "external"}}, "Дополнительные параметры выхода"),
            ({**base, "mux": {"enabled": True}}, "Активный Xray Mux"),
            ({**base, "streamSettings": {"sockopt": {"dialerProxy": "external"}}}, "параметры транспорта"),
            ({**base, "streamSettings": {"security": "tls", "tlsSettings": {"certificates": []}}}, "параметры TLS"),
            ({**base, "streamSettings": {"network": "grpc", "grpcSettings": {"multiMode": True}}}, "multiMode"),
            ({**base, "settings": {**SERVER, "id": UUID, "alterId": 4}}, "устаревшим alterId"),
            ({**base, "settings": {**SERVER, "id": UUID, "port": True}}, "порт сервера"),
            ({"protocol": "shadowsocks", "settings": {"servers": [SERVER, SERVER]}}, "одного сервера"),
            ({"protocol": "shadowsocks", "settings": {**SERVER, "method": "not-a-cipher"}}, "шифр Shadowsocks"),
            ({"protocol": "trojan", "settings": {**SERVER, "password": "test"}}, "режим безопасности"),
            ({"protocol": "socks", "settings": {**SERVER, "user": "only"}}, "поле pass"),
        ]
        for outbound, message in cases:
            with self.subTest(message=message):
                with self.assertRaisesRegex(ValueError, message):
                    parse_mihomo_outbound(outbound, "Node")
