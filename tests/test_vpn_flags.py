from io import BytesIO
from pathlib import Path
import struct
import sys
import unittest
from unittest.mock import Mock, call


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
from manage_ru_blocked import Handler, vpn_flag_images


class VpnFlagTests(unittest.TestCase):
    def request_flag(self, name):
        handler = Handler.__new__(Handler)
        handler.path = "/assets/vpn-flags/" + name
        handler.wfile = BytesIO()
        handler.send_response = Mock()
        handler.send_header = Mock()
        handler.send_error = Mock()
        handler.end_headers = Mock()
        handler.do_GET()
        return handler

    def test_serves_bundled_png_with_cache_headers(self):
        self.assertEqual(len(vpn_flag_images()), 256)
        for name in ("eu.png", "fi.png", "lv.png", "se.png", "un.png", "gb-sct.png"):
            with self.subTest(name=name):
                response = self.request_flag(name)
                response.send_response.assert_called_once_with(200)
                response.send_error.assert_not_called()
                data = response.wfile.getvalue()
                self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n")
                self.assertEqual(struct.unpack(">II", data[16:24]), (24, 18))
                response.send_header.assert_has_calls([
                    call("Content-Type", "image/png"),
                    call("Cache-Control", "public, max-age=86400"),
                    call("Content-Length", str(len(data))),
                ])

    def test_rejects_unknown_and_invalid_flag_paths(self):
        for name in ("zz.png", "../vpn-flags.json", "eu.svg"):
            with self.subTest(name=name):
                response = self.request_flag(name)
                response.send_error.assert_called_once_with(404)
                response.send_response.assert_not_called()
                self.assertEqual(response.wfile.getvalue(), b"")
