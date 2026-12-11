import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vendor/panel/panel"))
import configuration_draft as draft
import durable_io


class DurableReplaceTests(unittest.TestCase):
    def test_binary_replace_does_not_read_the_whole_file_for_the_draft(self):
        with TemporaryDirectory() as tmp:
            source, target = Path(tmp) / "download", Path(tmp) / "sing-box"
            source.write_bytes(b"client")
            with patch.object(Path, "read_bytes", side_effect=AssertionError("unexpected full-file read")), \
                    patch("durable_io.os.fsync") as fsync, patch("durable_io.sync_dir") as sync_dir:
                durable_io.replace(source, target)
            fsync.assert_called_once()
            sync_dir.assert_called_once_with(target.parent)
            self.assertFalse(source.exists())
            self.assertEqual(target.read_bytes(), b"client")

    def test_staged_replace_keeps_the_live_settings_unchanged(self):
        with TemporaryDirectory() as tmp, patch.object(draft, "ROOT", Path(tmp)), \
                patch.object(draft, "write_shadow", return_value="shadow") as shadow:
            source, target = Path(tmp) / "new", Path(tmp) / "rules/dns-settings.json"
            target.parent.mkdir()
            target.write_bytes(b"{}")
            source.write_bytes(b'{"ipv6": true}')
            token = draft.VIEW.set({"writing": True, "files": {}})
            try:
                durable_io.replace(source, target)
                self.assertEqual(draft.VIEW.get()["files"][target.name]["file"], "shadow")
            finally:
                draft.VIEW.reset(token)
            shadow.assert_called_once_with(b'{"ipv6": true}')
            self.assertFalse(source.exists())
            self.assertEqual(target.read_bytes(), b"{}")
