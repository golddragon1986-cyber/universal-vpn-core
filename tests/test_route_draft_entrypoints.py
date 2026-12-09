import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch


PANEL = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(PANEL))
import router_routes
import routes_table_ui


class RouteDraftEntrypointTests(unittest.TestCase):
    def test_routeros_embeds_only_batch_route_action_and_seeds_manual_rows(self):
        net = "203.0.113.65/32"
        manual = {
            ".id": "*1", "dst-address": net, "gateway": "172.31.41.2",
            "routing-table": "main", "comment": router_routes.PREFIX + "Manual",
            "active": True,
        }
        with patch.object(router_routes, "snapshot", return_value={"routes": [manual], "live": True}), \
                patch.object(router_routes, "target_choices", return_value=["SELECTOR"]), \
                patch.object(router_routes, "profile_match_routes", return_value=None), \
                patch.object(router_routes, "read_targets", return_value={}), \
                patch("routing_panel.read_settings", return_value={"main_proxy": "DIRECT"}), \
                patch("service_network_policy.draft_rules", return_value=[]), \
                patch("transit_mode.capture_mode", return_value=None), \
                patch("configuration_draft.load", return_value={}), \
                patch("vpn_balancers.route_labels", return_value={}):
            page = routes_table_ui.render_routeros({})

        self.assertIn('name="action" value="route_apply"', page)
        self.assertIn(f'data-manual-net="{net}"', page)
        self.assertIn('class="route-add-form" inert', page)
        for action in ("route_add", "route_target", "route_toggle", "route_metric", "route_delete"):
            self.assertNotIn(f'value="{action}"', page)
        self.assertNotIn('name="route_id"', page)

    def test_legacy_route_metric_intent_is_still_rolled_back(self):
        route = {".id": "*12", "dst-address": "203.0.113.65/32", "distance": "125", "disabled": "no"}
        router = Mock()
        router.routes.return_value = [route]
        with tempfile.TemporaryDirectory() as directory:
            journal = Path(directory) / "route-journal.json"
            journal.write_text(json.dumps({"action": "route_metric", "route": route, "rules": []}))
            with patch.object(router_routes, "JOURNAL", journal), \
                    patch.object(router_routes, "Router", return_value=router), \
                    patch.object(router_routes, "sync_container") as sync:
                router_routes.recover_pending()
            self.assertFalse(journal.exists())
        router.call.assert_called_once_with("ip/route/*12", "PATCH", {"distance": "125", "disabled": False})
        sync.assert_called_once_with([route], reload=False)
