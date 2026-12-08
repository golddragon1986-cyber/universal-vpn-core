from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import profile_geosite


def varint(number):
    buffer = bytearray()
    while number > 127:
        buffer.append((number & 127) | 128)
        number >>= 7
    buffer.append(number)
    return bytes(buffer)


def message(field, payload):
    return varint(field << 3 | 2) + varint(len(payload)) + payload


def category(name, entries):
    result = message(1, name.encode())
    for kind, value, attrs in entries:
        domain = b"\x08" + varint(kind) + message(2, value.encode())
        for attr in attrs:
            # A false boolean attribute still contributes the key to Mihomo selectors.
            domain += message(3, message(1, attr.encode()) + b"\x10\x00")
        result += message(2, domain)
    return message(1, result)


class ProfileGeoSiteTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(TemporaryDirectory()))
        self.source = self.root / "GeoSite.dat"
        self.cache = self.root / "exports"
        self.compiled = []

        def fake_compile(args, **options):
            self.assertEqual(args[1:4], ["convert-ruleset", "domain", "text"])
            data = Path(args[4]).read_text(encoding="utf-8").splitlines()
            self.compiled.append(data)
            Path(args[5]).write_bytes(b"mrs")

        self.enterContext(patch.object(profile_geosite.subprocess, "run", side_effect=fake_compile))

    def export(self, *categories):
        return profile_geosite.export(categories, source=self.source, directory=self.cache)

    def test_splits_exact_suffix_keyword_and_regex_and_matches_all_attributes(self):
        self.source.write_bytes(category("NETWORK", [
            (2, "subdomains.example", ("core", "extra")),
            (3, "exact.example", ("core",)),
            (0, "tracker", ("extra",)),
            (1, r"^ID\d{1,2}\.example$", ("CORE", "extra")),
        ]) + category("SECOND", [(2, "second.example", ())]))

        with patch.object(profile_geosite, "_category_payloads", wraps=profile_geosite._category_payloads) as scan:
            providers = self.export("network", "NETWORK@ EXTRA @core", "second", "network@missing")
            scan.assert_called_once()

        whole = list(providers["network"].values())
        selected = list(providers["NETWORK@ EXTRA @core"].values())
        self.assertEqual([(row["behavior"], row["format"]) for row in whole],
                         [("domain", "mrs"), ("classical", "text")])
        self.assertEqual(self.compiled,
                         [["+.subdomains.example", "exact.example"], ["+.subdomains.example"], ["+.second.example"]])
        self.assertEqual(Path(whole[1]["path"]).read_text(encoding="utf-8").splitlines(), [
            "DOMAIN-KEYWORD,tracker", r"DOMAIN-REGEX,(?!\A\z)(?-i:^ID\d{1,2}\.example$)",
        ])
        self.assertEqual(Path(selected[1]["path"]).read_text(encoding="utf-8").splitlines(), [
            r"DOMAIN-REGEX,(?!\A\z)(?-i:^ID\d{1,2}\.example$)",
        ])
        empty = list(providers["network@missing"].values())
        self.assertEqual(empty[0]["behavior"], "classical")
        self.assertEqual(Path(empty[0]["path"]).read_bytes(), b"")

    def test_reuses_cache_and_rebuilds_after_asset_replacement(self):
        self.source.write_bytes(category("ONE", [(3, "first.example", ())]))
        before = self.export("one")
        with patch.object(profile_geosite, "_category_payloads", side_effect=AssertionError("cache was bypassed")):
            self.assertEqual(self.export("one"), before)

        updated = self.root / "updated.dat"
        updated.write_bytes(category("ONE", [(3, "second.example", ())]))
        updated.replace(self.source)
        after = self.export("one")
        self.assertEqual(list(before["one"]), list(after["one"]))
        self.assertNotEqual(before, after)
        self.assertEqual(self.compiled, [["first.example"], ["second.example"]])

    def test_missing_and_negated_selectors_have_explicit_errors(self):
        self.source.write_bytes(category("ONE", [(3, "exact.example", ())]))
        with self.assertRaisesRegex(ValueError, "missing: absent"):
            self.export("absent")
        with self.assertRaisesRegex(ValueError, "Invalid GeoSite category"):
            self.export("!one")


if __name__ == "__main__":
    unittest.main()
