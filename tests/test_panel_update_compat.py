import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "vendor/panel/panel"))


class PanelUpdateCompatibilityTests(unittest.TestCase):
    def test_legacy_updater_accepts_bundle_and_the_bundled_yaml_loader_works(self):
        baseline = ROOT / "version/panel/0.6.5/panel.tar.gz"
        with tarfile.open(baseline, "r:gz") as archive:
            updater = archive.extractfile("panel/panel_updater.py").read()
        legacy = {"__name__": "legacy_panel_updater"}
        exec(compile(updater, "legacy_panel_updater.py", "exec"), legacy)
        version = (ROOT / "version/panel/VERSION").read_text(encoding="ascii").strip()
        with tempfile.TemporaryDirectory() as folder:
            work = Path(folder)
            bundle = work / "panel.tar.gz"
            subprocess.run([sys.executable, "-B", str(ROOT / "scripts/build-panel-release.py"),
                            version, str(bundle)], check=True, capture_output=True)
            stage = work / "panel"
            stage.mkdir()
            legacy["_extract"](bundle, stage, version)
            self.assertTrue((stage / "pyyaml-6.0.4.json").is_file())
            self.assertFalse((stage / "pyyaml-6.0.4.pyz").exists())
            subprocess.run(
                [sys.executable, "-I", "-S", "-B", "-c",
                 "import sys; sys.path.insert(0, sys.argv[1]); "
                 "from vpn_subscription_yaml import parse_mihomo_yaml; "
                 "feed = 'proxies: [{name: test, type: http, server: example.test, port: 443}]'; "
                 "assert parse_mihomo_yaml(feed, max_nodes=1)[0]['name'] == 'test'; "
                 "import yaml; assert yaml.__version__ == '6.0.4'", str(stage)],
                check=True, capture_output=True,
            )
