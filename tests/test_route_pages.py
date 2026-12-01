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


def displayed_networks(html):
    return re.findall(r'<td>(\d+\.\d+\.\d+\.\d+/\d+)</td>', html)


class RoutePageTests(unittest.TestCase):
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
