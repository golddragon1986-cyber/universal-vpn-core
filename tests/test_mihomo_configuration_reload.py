import importlib.util
import os
import sys
import tempfile
import types
import unittest
from pathlib import Path
from unittest.mock import Mock, patch


PACKAGE = Path(__file__).resolve().parents[1] / "vendor" / "panel"
sys.path.insert(0, str(PACKAGE / "panel"))

import boot_config
import client_policy


def apply_module():
    spec = importlib.util.spec_from_file_location("test_apply_config", PACKAGE / "panel/apply-service-routes.py")
    module = importlib.util.module_from_spec(spec)
    if sys.platform == "win32":
        # File locking is only needed by the Linux command-line entry point.
        with patch.dict(sys.modules, {"fcntl": types.ModuleType("fcntl")}):
            spec.loader.exec_module(module)
    else:
        spec.loader.exec_module(module)
    return module


class ConfigurationReloadTests(unittest.TestCase):
    def test_reload_uses_managed_template_and_verifies_removed_rules(self):
        apply = apply_module()
        template = (PACKAGE / "default-config.yaml").read_text(encoding="utf-8")
        template = template.replace(apply.RULE_BEGIN, apply.RULE_BEGIN + "\n  - DOMAIN-SUFFIX,new.test,SELECTOR")
        previous = template.replace("new.test", "old.test")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            settings = root / "routing-settings.json"
            settings.write_text('{"main_proxy":"LOADBALANCE"}', encoding="utf-8")
            candidate = root / "candidate.yaml"
            candidate.write_text(previous, encoding="utf-8")
            managed = root / "template.yaml"
            managed.write_text(template, encoding="utf-8")

            dns = Mock(side_effect=lambda text: text.replace("enhanced-mode: fake-ip", "enhanced-mode: redir-host"))

            with patch.multiple(apply, CANDIDATE=str(candidate), TEMPLATE=str(managed), SETTINGS=str(settings),
                                LAST_GOOD=str(root / "last-good")), \
                    patch.object(apply, "durable_replace", side_effect=os.replace), \
                    patch.object(apply, "api_json", return_value={"now": "LOADBALANCE"}), \
                    patch.object(apply, "put_config"), \
                    patch.object(apply, "urlopen") as flush, \
                    patch.object(apply, "verify", return_value=1) as verify, \
                    patch.dict(sys.modules, dns_panel=types.SimpleNamespace(apply_settings=dns)), \
                    patch("network_priority.apply", side_effect=lambda text: text), \
                    patch("quick_scenarios.compose", side_effect=lambda text, _: text), \
                    patch("log_panel.saved_level", return_value="error"), \
                    patch("router_routes.read_targets", return_value={}), \
                    patch("transit_mode.active", return_value=False), \
                    patch("transit_mode.active_port_matches", return_value=[]), \
                    patch.object(client_policy, "read", return_value=[
                        {"id": "client", "list": "lab", "address": "192.0.2.0/24",
                         "route": "LOADBALANCE", "enabled": True}
                    ]), \
                    patch.object(client_policy, "sync_transit"), \
                    patch("builtins.print"):
                apply.main()

            dns.assert_called_once_with(template)
            verify.assert_called_once_with({"old.test", "new.test"})
            self.assertEqual([call.args[0].full_url.removeprefix(apply.API) for call in flush.call_args_list],
                             ["/cache/fakeip/flush", "/cache/dns/flush"])
            result = candidate.read_text(encoding="utf-8")
            self.assertIn('SRC-IP-CIDR,192.0.2.0/24,LOADBALANCE', result)
            self.assertIn("enhanced-mode: redir-host", result)
            self.assertIn("log-level: error", result)
            self.assertIn("198.18.0.0/16", result)
            self.assertNotIn("old.test", result)

    def test_readiness_installs_client_routes_once_on_cold_start_and_reload(self):
        for reload in (False, True):
            with self.subTest(reload=reload), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                candidate = root / "candidate.yaml"
                candidate.write_text((PACKAGE / "default-config.yaml").read_text(encoding="utf-8"), encoding="utf-8")
                (root / "ru-blocked-domain.txt").write_text("", encoding="utf-8")
                apply = apply_module()
                providers = {"providers": {"SRV": {}, "USER-MANAGED": {}}}
                with patch.dict(os.environ, {"MIHOMO_BOOT_PREPARED": "1"}), \
                        patch.multiple(boot_config, BASE=root, CANDIDATE=candidate), \
                        patch.object(boot_config, "apply_module", return_value=apply), \
                        patch.object(boot_config, "api", side_effect=[{}, {}, providers]), \
                        patch.object(apply, "urlopen"), patch("log_panel.restore_level"), \
                        patch("routing_panel.read_settings", return_value={"main_proxy": "DIRECT"}), \
                        patch("routing_panel.set_global_proxy"), patch("domain_provider.verify_provider"), \
                        patch.object(apply, "verify"), patch.object(apply, "save_last_good"), \
                        patch.object(client_policy, "sync_transit"), \
                        patch.object(client_policy, "runtime") as runtime, patch("builtins.print"):
                    boot_config.ready(reload_config=reload)
                runtime.assert_called_once()
