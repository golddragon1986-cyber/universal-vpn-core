"""Verify that opening either route view returns its first page."""
import re
import sys
import unittest
from pathlib import Path
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / 'vendor' / 'panel' / 'panel'
sys.path.insert(0, str(PANEL))
import routes_table_ui as routes
import router_routes
import service_network_policy
from ui_i18n import text


def displayed_networks(html):
    return re.findall(r'<td>(\d+\.\d+\.\d+\.\d+/\d+)</td>', html)


class RoutePageTests(unittest.TestCase):
    def test_scenario_routes_link_to_the_owner_and_its_rule_in_both_views(self):
        owned = {'id': 'owned-id', 'name': 'Owned', 'networks': ['203.0.113.8/32'],
                 'target': 'TRANSIT', 'quick_scenario': 'scenario-4', 'routeros_export': True}
        shared = {'id': 'shared-id', 'name': 'Shared', 'networks': ['203.0.113.9/32'],
                  'target': 'TRANSIT', 'routeros_export': True}
        settings = {'scenario_profiles': {'scenario-4': {'name': 'Custom & routing'}}}
        with patch.object(router_routes, 'snapshot', return_value={'live': True, 'routes': []}), \
                patch.object(router_routes, 'target_choices', return_value=['TRANSIT']), \
                patch.object(router_routes, 'read_targets', return_value={}), \
                patch.object(service_network_policy, 'draft_rules', return_value=[owned, shared]), \
                patch('routing_panel.read_settings', return_value=settings), \
                patch('quick_report.service_destinations', return_value=set()), \
                patch('transit_mode.capture_mode', return_value=None), \
                patch('route_draft_ui.render', return_value=('', '')):
            for params in ({'route_view': ['container']}, {}):
                with self.subTest(params=params):
                    page = routes.render_table(params)
                    self.assertIn(f'<th>{text("Сеть")}</th><th>{text("Сценарий")}</th>', page)
                    self.assertRegex(page, r'<td>203\.0\.113\.8/32</td><td><a [^>]+edit=scenario-4"[^>]*>'
                                           r'Custom &amp; routing</a></td><td><a [^>]+edit=scenario-4'
                                           r'&amp;service_id=owned-id"[^>]*>Owned</a></td>')
                    self.assertRegex(page, r'<td>203\.0\.113\.9/32</td><td>—</td><td><a '
                                           r'[^>]+service_id=shared-id#service-editor"[^>]*>Shared</a></td>')

    def test_routeros_renders_first_page_without_load_flag(self):
        nets = [f'203.0.113.{index}/32' for index in range(30)]
        observed = [
            {'dst-address': net, 'comment': router_routes.SERVICE_ROUTE, 'active': True}
            for net in nets
        ]
        with patch.object(router_routes, 'snapshot', return_value={'live': True, 'routes': observed}), \
             patch.object(router_routes, 'target_choices', return_value=['SELECTOR']), \
             patch.object(router_routes, 'read_targets', return_value={}), \
             patch.object(service_network_policy, 'draft_rules', return_value=[]), \
             patch('transit_mode.capture_mode', return_value=None), \
             patch('route_draft_ui.render', return_value=('', '')):
            first = routes.render_table({})
            second = routes.render_table({'page': ['2']})

        self.assertEqual(displayed_networks(first), nets[:25])
        self.assertEqual(displayed_networks(second), nets[25:])

    def test_container_paginates_across_rules_and_filters(self):
        first_nets = [f'203.0.113.{index}/32' for index in range(10)]
        second_nets = [f'198.51.100.{index}/32' for index in range(22)]
        items = [
            {'id': 'first', 'name': 'First', 'networks': first_nets, 'target': 'TRANSIT'},
            {'id': 'second', 'name': 'Second', 'networks': second_nets, 'target': 'SELECTOR'},
        ]
        with patch.object(service_network_policy, 'draft_rules', return_value=items), \
             patch('quick_report.service_destinations', return_value={first_nets[0]}), \
             patch.object(router_routes, 'read_targets', return_value={}):
            view = {'route_view': ['container']}
            first = routes.render_table(view)
            second = routes.render_table({**view, 'page': ['2']})
            selected = routes.render_table({**view, 'rule': ['second'], 'q': ['198.51.100.0/29']})

        expected = first_nets[1:] + second_nets
        self.assertEqual(displayed_networks(first), expected[:25])
        self.assertEqual(displayed_networks(second), expected[25:])
        self.assertEqual(displayed_networks(selected), second_nets[:8])
