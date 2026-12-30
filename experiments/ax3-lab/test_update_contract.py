"""Offline release checks. No image program, RouterOS or GitHub request is run."""
import copy
import json
import os
from pathlib import Path
import tempfile
import unittest

from build_release_092 import encode
from update_contract import CONTRACT, ContractError, MANIFEST_LIMIT, manifest, parse_manifest, version_key, check_image
from oci_layers import registry_row
from veth import dockerhub
from verify_update_kit import check_catalog, check_docker, check_github, sha, verify_kit


class UpdateContractTests(unittest.TestCase):
    def setUp(self):
        self.target = "0.94b"
        self.doc = manifest("0.93b")
        self.doc.update(version=self.target, update=CONTRACT["template"].copy())
        for name, row in self.doc["images"].items():
            row["version"] = self.target + ("-upx" if "-upx." in name else "")

    def verify(self, doc):
        return check_catalog(parse_manifest(encode(doc), self.target))

    def test_existing_catalogs_and_future_release(self):
        for v in ("0.91b", "0.92b", "0.93b"):
            self.assertIn("install-latest.rsc", check_catalog(manifest(v)))
        self.assertIn(b'"v0.94b"', self.verify(self.doc)["install-latest.rsc"])

    def test_release_candidate_keeps_the_channel_separate(self):
        self.assertLess(version_key("0.94b"), version_key("0.95rc"))
        self.assertLess(version_key("0.95rc"), version_key("0.95b"))
        self.assertLess(version_key("0.95b"), version_key("0.96b"))
        self.assertLess(version_key("0.96b"), version_key("0.97b"))
        for value in ["0.95rc1", "0.95b/rc","v0.95rc","0.95rc;"]:
            with self.assertRaises(ContractError):
                version_key(value)
        doc=copy.deepcopy(self.doc)
        doc["version"]="0.95rc"
        for name, row in doc["images"].items():
            row["version"]="0.95rc"+("-upx" if "-upx." in name else "")
        scripts=check_catalog(parse_manifest(encode(doc),"0.95rc"))
        self.assertIn(b'"v0.95rc"',scripts["install-latest.rsc"])
        self.assertIn(b'uvpn095rc',scripts["01-install.rsc"])
        check_github(dict(tag_name="v0.95rc",draft=False,prerelease=True,assets=[]),"0.95rc",{})
        normal = dict(tag_name="v0.95b", draft=False, prerelease=False, assets=[])
        check_github(normal, "0.95b", {})
        for bad in (dict(tag_name="v0.95rc", prerelease=True), dict(prerelease=True)):
            with self.assertRaisesRegex(ContractError, "RELEASE_GITHUB"):
                check_github({**normal, **bad}, "0.95b", {})

    def test_dual_identity(self):
        doc=copy.deepcopy(self.doc)
        name="universal-vpn-core-arm64.tar"
        row=doc["images"][name]
        alloc=row["sizes"]["blocks_4k"]
        row["registry"]=dict(image_id="c"*64,bytes=row["bytes"],sha256="b"*64,
            layers=[dict(name=role,sha256=str(i)*64,diff_id=str(i+4)*64,bytes=1048576,
                         blocks_4k=(alloc-8192 if i==1 else 4096))
                    for i,role in enumerate(("base","core","panel"),1)])
        check_image(self.target,"arm64",row)
        hub=registry_row(row)
        self.assertNotEqual(row["image_id"],hub["image_id"])
        self.assertNotIn("layer_sha256",hub)
        self.assertEqual(dockerhub.images(doc)["0.94b-arm64"]["image_id"],hub["image_id"])
        for attr,value in [("image_id",row["image_id"]),("sha256",row["sha256"]),("layers",[]),
                           ("unexpected","extra"),("bytes",-3)]:
            broken=copy.deepcopy(row)
            broken["registry"][attr]=value
            with self.subTest(field=attr), self.assertRaises(ContractError):
                check_image(self.target,"arm64",broken)

    def test_policy_failures(self):
        for field, value, code in (
                ("component_updates", False, "RELEASE_ABI"),
                ("component_updates", 1, "RELEASE_ABI"),
                ("component_abi", self.doc["redirect_abi"], "RELEASE_ABI"),
                ("redirect_abi", None, "RELEASE_ABI"),
                ("min_image_version", "0.94b", "RELEASE_ABI"),
                ("min_image_version", "0.95b", "RELEASE_MIGRATION"),
                ("arm64_page_kib", 16, "RELEASE_ABI"),
                ("clean_install_required", True, "RELEASE_MIGRATION"),
                ("mihomo", "1.19.36", "RELEASE_VERSION"),
                ("version", "0.95b", "RELEASE_VERSION"),
                ("update", None, "RELEASE_CONTRACT")):
            with self.subTest(field=field, value=value), self.assertRaises(ContractError) as err:
                self.verify({**self.doc, field: value})
            self.assertEqual(err.exception.code, code)
        for key in ("schema", "data", "health", "allow_downgrade"):
            with self.subTest(key=key), self.assertRaises(ContractError) as err:
                self.verify({**self.doc, "update": {**self.doc["update"], key: 1 if key != "schema" else True}})
            self.assertEqual(err.exception.field, "update." + key)

    def test_strict_json_and_size_limit(self):
        valid = encode(self.doc)
        parse_manifest(valid.ljust(MANIFEST_LIMIT), self.target)
        for invalid in [valid.ljust(MANIFEST_LIMIT + 1), b'{"a":1,"a":2}', b'\xef\xbb\xbf' + valid, b"{",
                        b'{"a":NaN,' + valid[1:]]:
            with self.assertRaises(ContractError):
                parse_manifest(invalid, self.target)

    def test_architecture_and_variant_mismatches(self):
        name = "universal-vpn-core-arm64-upx.tar"
        for field, bad in [
                ("platform", "linux/amd64"), ("version", "0.94b"),
                ("image_id", self.doc["images"]["universal-vpn-core-armv7.tar"]["image_id"]),
                ("stream", {}), ("packed_panel_sha256", None),
                ("packed_core_sha256", "z" * 64), ("panel_sha256", "a" * 64),
                ("sizes.blocks_4k", 104 * 1024**2 - 1), ("sizes.files", 96 * 1024**2 + 1),
                ("sizes.core", 1), ("sizes.panel", "1234567"), ("bytes", 33 * 1024**2)]:
            doc = copy.deepcopy(self.doc)
            row = doc["images"][name]
            if field.startswith("sizes."):
                row = row["sizes"]
            row[field.split(".")[-1]] = bad
            with self.subTest(field=field), self.assertRaises(ContractError):
                self.verify(doc)
        del self.doc["images"][name]
        with self.assertRaisesRegex(ContractError, "RELEASE_IMAGES"):
            self.verify(self.doc)

    def test_kit_is_read_only_on_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            data = encode(self.doc)
            (root / "BUILD-INFO.json").write_bytes(data)
            pins = root / "SHA256SUMS"
            pins.write_text("0" * 64 + "  BUILD-INFO.json\n")
            before = pins.read_bytes()
            with self.assertRaisesRegex(ContractError, "RELEASE_SUMS"):
                verify_kit(root, self.target)
            self.assertEqual(pins.read_bytes(), before)
            pins.write_text(sha(data) + "  BUILD-INFO.json\n")
            with self.assertRaisesRegex(ContractError, "01-install.rsc"):
                verify_kit(root, self.target)
            (root / "01-install.rsc").write_bytes(b"old")
            with self.assertRaisesRegex(ContractError, "RELEASE_INSTALLER"):
                verify_kit(root, self.target)
            with self.assertRaisesRegex(ContractError, "universal-vpn-core-armv7.tar"):
                verify_kit(root, self.target, installers=False)

    def test_github_upload_consistency(self):
        name = "BUILD-INFO.json"
        expected = {name: (145, "1" * 64)}
        url = f"https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v{self.target}/{name}"
        row = dict(name=name, digest="sha256:" + "1" * 64, size=145, state="uploaded", browser_download_url=url, id=1)
        meta = dict(tag_name="v" + self.target, draft=False, prerelease=False, assets=[row])
        check_github(meta, self.target, expected)
        for bad in [dict(draft=True), dict(prerelease=True), dict(tag_name="v0.93b"),
                    dict(assets=[]), dict(assets=[row, row])] + [
                        dict(assets=[{**row, field: value}]) for field, value in (
                        ("state", "new"), ("digest", None), ("size", 146), ("id", 0), ("browser_download_url", "bad"))]:
            with self.subTest(bad=bad), self.assertRaisesRegex(ContractError, "RELEASE_GITHUB"):
                check_github({**meta, **bad}, self.target, expected)

    @unittest.skipUnless(os.getenv("UVPNC_TEST_VERSION_KITS"), "Requires release archives")
    def test_real_archives_and_installers(self):
        for version in ("0.91b", "0.92b", "0.93b"):
            verify_kit(Path(os.environ["UVPNC_TEST_VERSION_KITS"]) / ("release-" + version), version)

    def test_registry_identity(self):
        blob = {"digest": "sha256:" + "1" * 64, "size": 1531107}
        expected = {"config": {"digest": "sha256:" + "2" * 64}, "layers": [blob]}
        with tempfile.TemporaryDirectory() as tmp:
            file = Path(tmp) / "0.94b-arm64.json"
            with self.assertRaisesRegex(ContractError, "RELEASE_DOCKER"):
                check_docker(file, expected)
            file.write_bytes(encode(expected))
            check_docker(file, expected)
            for bad in [{"manifests": []}, {"layers": [blob, blob]}, {"config": {"digest": "wrong"}},
                        {"layers": [{**blob, "size": 112}]}, {"layers": [{**blob, "digest": "wrong"}]}]:
                file.write_bytes(encode(bad if "manifests" in bad else {**expected, **bad}))
                with self.assertRaisesRegex(ContractError, "RELEASE_DOCKER"):
                    check_docker(file, expected)


if __name__ == "__main__":
    unittest.main()
