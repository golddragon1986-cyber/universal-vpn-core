"""Verify profile-route display context without writing RouterOS routes."""

import sys
import unittest
from pathlib import Path
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / 'vendor' / 'panel' / 'panel'
sys.path.insert(0, str(PANEL))

import router_routes
from configuration_draft import VIEW


class ProfileRouteContextTests(unittest.TestCase):
    def test_selects_profile_context_and_separates_draft_from_applied(self):
        geo_sources = {'GeoIP.dat': {'url': 'https://example.test/geoip.dat'}}
        node = {'proxy': {'name': 'example.riga'}, 'source_label': 'Provider profile',
                'provider_scenario': {'name': 'Edited profile'}, 'subscription': 'subscription',
                'provider_profile': {'rules': ['GEOIP,ru,DIRECT,no-resolve'], 'geo_sources': geo_sources}}
        db = {'nodes': [node], 'subscriptions': {'subscription': {'name': 'Plan VPN'}}}
        rows = [{'position': 1, 'match': 'GEOIP,ru,no-resolve', 'target': 'TRANSIT'}]
        connection = {'main_proxy': 'CHANNEL-example-riga'}
        settings = {**connection, 'subscription_scenario': 'subscription:example.riga'}
        with (patch('proxy_manager.read', return_value=db),
              patch('routing_panel.read_settings', return_value=settings) as read_settings,
              patch('vpn_provider_scenario.route_rows', return_value=rows) as route_rows,
              patch.object(router_routes, 'Router') as router):
            applied = router_routes.profile_match_routes(settings)
            self.assertEqual(applied, {'channel': 'example.riga', 'name': 'Edited profile',
                                       'applied': True, 'rows': rows, 'geo_sources': geo_sources})
            route_rows.assert_called_once_with(node, subscription_name='Plan VPN', applied=True)

            def read_outside_preview():
                self.assertIsNone(VIEW.get())
                return connection

            read_settings.side_effect = read_outside_preview
            preview = {'files': {}, 'revision': 1}
            token = VIEW.set(preview)
            try:
                draft = router_routes.profile_match_routes(settings)
                self.assertIs(VIEW.get(), preview)
            finally:
                VIEW.reset(token)
            self.assertEqual(draft, {**applied, 'applied': False})
            route_rows.assert_called_with(node, subscription_name='Plan VPN', applied=False)
            router.assert_not_called()

    def test_does_not_infer_a_profile_from_a_balancer_or_an_ordinary_connection(self):
        db = {'nodes': [{'proxy': {'name': 'plain'}},
                        {'proxy': {'name': 'riga'}, 'provider_profile': {'rules': ['GEOIP,ru,DIRECT']}}]}
        with (patch('proxy_manager.read', return_value=db) as read_db,
              patch('routing_panel.read_settings') as read_settings,
              patch('vpn_provider_scenario.route_rows') as route_rows):
            self.assertIsNone(router_routes.profile_match_routes({'main_proxy': 'LOADBALANCE'}))
            read_db.assert_not_called()
            self.assertIsNone(router_routes.profile_match_routes({'main_proxy': 'CHANNEL-plain'}))
            route_rows.assert_not_called()
            read_settings.assert_not_called()
