"""Synthetic recovery fixtures only. No router or network access."""
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

if __package__:
    from . import vault
else:
    import vault


class RecoveryVaultTests(unittest.TestCase):
    def setUp(self):
        cache = tempfile.TemporaryDirectory()
        self.addCleanup(cache.cleanup)
        self.file = Path(cache.name) / "backup" / "update.journal"
        self.key = "Пример пароля · 🗝"
        self.meta = {"tx": "abc41234", "step": "ready", "dirs": ["данные", "пусто"],
                     "configuration": {"DNS": True, "port": 53}}
        self.secret = b"https://example.invalid/synthetic-token"
        self.payload = {
            "данные/.subscription-hwid": self.secret,
            "01-install.rsc": b"\x00\x01\x1a\x0d\x0a" + bytes(range(256)),
            "zero": b"",
        }

    def start(self):
        vault.write(self.file, self.key, self.meta, self.payload)
        return self.file.read_bytes()

    def test_roundtrip(self):
        self.payload["данные/объём"] = b"a" * vault._BLOCK + b"b" * vault._BLOCK + b"c"
        ciphertext = self.start()
        self.assertNotIn(self.key.encode(), ciphertext)
        self.assertNotIn(self.secret, ciphertext)
        self.assertNotIn(b"01-install.rsc", ciphertext)
        self.assertNotIn(self.meta["tx"].encode(), ciphertext)
        self.assertEqual(vault.read(self.file, self.key), (self.meta, self.payload))
        if os.name == "posix":
            self.assertEqual(self.file.stat().st_mode & 0o777, 0o600)
        # Repeated encrypted chunks cannot be swapped.
        start = vault._HEADER.size + vault._HEADER.unpack(ciphertext[:vault._HEADER.size])[-1] + vault._TAG
        start += sum(len(v) + vault._TAG for v in self.payload.values() if 0 < len(v) < vault._BLOCK)
        n = vault._BLOCK + vault._TAG
        self.file.write_bytes(ciphertext[:start] + ciphertext[start+n:start+2*n]
                              + ciphertext[start:start+n] + ciphertext[start+2*n:])
        with self.assertRaises(vault.VaultError):
            vault.read(self.file, self.key)

    def test_wrong_password_and_corruption(self):
        data = self.start()
        with self.assertRaises(vault.VaultError) as err:
            vault.read(self.file, "do-not-log-this")
        self.assertNotIn("do-not-log-this", str(err.exception))
        self.assertNotIn(self.secret.decode(), str(err.exception))
        for bad in (b"", data[:19], data[:-1], data + b"x",
                    data[:-1] + bytes([data[-1] ^ 1]), data[:18] + bytes([data[18] ^ 1]) + data[19:]):
            self.file.write_bytes(bad)
            with self.assertRaises(vault.VaultError):
                vault.read(self.file, self.key)

    def test_exclusive_create_and_transaction_ownership(self):
        data = self.start()
        with self.assertRaises(vault.VaultError):
            vault.write(self.file, self.key, self.meta, self.payload)
        with self.assertRaises(vault.VaultError):
            vault.write(self.file, self.key, dict(self.meta, tx="other"), self.payload, replace=True)
        with self.assertRaises(vault.VaultError):
            vault.write(self.file, "wrong", self.meta, self.payload, replace=True)
        self.assertEqual(data, self.file.read_bytes())
        vault.write(self.file, self.key, self.meta, self.payload, replace=True)
        self.assertNotEqual(data, self.file.read_bytes())
        after = dict(self.meta, step="copy")
        vault.write(self.file, self.key, after, self.payload, replace=True)
        self.assertEqual(vault.read(self.file, self.key), (after, self.payload))

    def test_failed_write_or_verification_keeps_previous_journal(self):
        original = self.start()
        for target in ("_encode", "os.replace", "os.fsync"):
            with patch.object(vault.os if target.startswith("os.") else vault, target.split(".")[-1],
                              side_effect=OSError("sensitive source details")):
                with self.assertRaises(vault.VaultError) as err:
                    vault.write(self.file, self.key, self.meta, self.payload, replace=True)
                self.assertNotIn("sensitive source details", str(err.exception))
            self.assertEqual(original, self.file.read_bytes())
            self.assertEqual(list(self.file.parent.iterdir()), [self.file])
        with patch.object(vault, "_encode", side_effect=lambda out, *_: out.write(b"broken")):
            with self.assertRaises(vault.VaultError):
                vault.write(self.file, self.key, self.meta, self.payload, replace=True)
        self.assertEqual(original, self.file.read_bytes())
        self.assertEqual(list(self.file.parent.iterdir()), [self.file])

    def test_reject_unsafe_paths_size_and_missing_secrets(self):
        for name in ("", ".", "..", "sub/../x", "./data", "/root", "dir/", "a//b",
                     r"dir\x", "c:/file", "NUL.txt", "a\x00z", "a:b", "name.", "x ", "x\n"):
            with self.assertRaises(vault.VaultError):
                vault.write(self.file, self.key, self.meta, {name: b""})
            with self.assertRaises(vault.VaultError):
                vault.write(self.file, self.key, dict(self.meta, dirs=[name]), {})
        for files in ({"x": b"", "x/y": b""}, {"Y": b"", "y": b""}, {"пусто": b""}):
            with self.assertRaises(vault.VaultError):
                vault.write(self.file, self.key, self.meta, files)
        with self.assertRaises(vault.VaultError):
            vault.write(self.file, self.key, {}, self.payload)
        with self.assertRaises(vault.VaultError):
            vault.write(self.file, "", self.meta, self.payload)
        with patch.object(vault, "_MAX_DATA", 100):
            with self.assertRaises(vault.VaultError):
                vault.write(self.file, self.key, self.meta, self.payload)
        self.assertFalse(self.file.exists())


if __name__ == "__main__":
    unittest.main()
