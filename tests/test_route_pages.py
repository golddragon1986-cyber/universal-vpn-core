"""Verify that opening either route view returns its first page."""
import re
import sys
import unittest
from pathlib import Path
from unittest.mock import patch


PANEL = Path(__file__).resolve().parents[1] / 'vendor' / 'panel' / 'panel'
sys.path.insert(0, str(PANEL))
import routes_table_ui as routes
import panel_layout
import router_routes
import service_network_policy
from ui_i18n import text


def displayed_networks(html):
    return re.findall(r'<td>(\d+\.\d+\.\d+\.\d+/\d+)</td>', html)


class RoutePageTests(unittest.TestCase):
    def test_profile_routes_expand_ipv4_and_preserve_shared_routes(self):
        private = {'kind': 'GEOIP', 'value': 'private', 'no_resolve': True}
        profile = {
            'channel': 'profile&id', 'name': 'Plan & VPN', 'applied': False,
            'geo_sources': {'GeoIP.dat': {'url': 'https://example.test/geoip.dat'}},
            'rows': [
                {'position': 1, 'conditions': {'kind': 'GEOSITE', 'value': 'youtube', 'no_resolve': False},
                 'target_label': 'Provider pool', 'fallback': False},
                {'position': 2, 'conditions': {'kind': 'IP-CIDR', 'value': '198.51.100.0/24', 'no_resolve': True},
                 'target_label': 'TRANSIT', 'fallback': False},
                {'position': 3, 'conditions': private, 'target_label': 'TRANSIT', 'fallback': False,
                 'editor_index': 4, 'editor_revision': 'profile-rev'},
                {'position': 4, 'conditions': private, 'target_label': 'TRANSIT', 'fallback': False},
                {'position': 5, 'conditions': None, 'target_label': 'Provider pool', 'fallback': True},
            ],
        }
        native = {'id': 'native', 'name': 'Regular', 'networks': ['203.0.113.8/32'], 'target': 'SELECTOR'}
        old = {'id': 'geo', 'name': 'Old scenario route', 'networks': ['192.0.2.0/24'],
               'target': 'TRANSIT', 'quick_scenario': 'scenario-4'}
        settings = {'scenario_profiles': {'scenario-4': {'name': 'Ordinary scenario'}}}
        view = {'route_view': ['container']}
        with patch.object(router_routes, 'profile_match_routes', return_value=profile), \
                patch.object(router_routes, 'snapshot', return_value={'live': True, 'routes': []}), \
                patch.object(router_routes, 'target_choices', return_value=['SELECTOR']), \
                patch.object(router_routes, 'read_targets', return_value={}), \
                patch.object(service_network_policy, 'draft_rules', return_value=[native, old]), \
                patch('routing_panel.read_settings', return_value=settings), \
                patch('quick_report.service_destinations', return_value=set()), \
                patch('transit_mode.capture_mode', return_value=None), \
                patch('route_draft_ui.render', return_value=('', '')), \
                patch('vpn_profile_runtime.cached_geoip_networks', return_value=['10.0.0.0/8', '172.16.0.0/12']) as geo, \
                patch.object(routes, 'container_total_key', side_effect=lambda selected='', query='': ('state', selected, query)), \
                patch.object(routes, '_CONTAINER_TOTALS', {}), \
                patch.object(routes, 'PAGE_SIZE', 3):
            self.assertEqual(routes.container_route_count(), 5)
            geo.assert_called_once_with('private', geo_sources=profile['geo_sources'])
            page = routes.render_table(view)
            next_page = routes.render_table({**view, 'page': ['2']})
            selected = routes.render_table({**view, 'rule': ['profile:profile&id:2'], 'q': ['198.51.100.30']})
            domain_search = routes.render_table({**view, 'q': ['youtube']})
            ip_search = routes.render_table({**view, 'q': ['172.20.1.1']})
            routeros = routes.render_table({})

        self.assertIn(f'<th>{text("Сеть")}</th>', page)
        self.assertIn('profile_scenario=profile%26id', page)
        self.assertIn('return_tab=routes', page)
        self.assertIn('Plan &amp; VPN', page)
        self.assertNotIn('Old scenario route', page)
        self.assertIn('<span data-container-route-total="5">5</span>', page)
        self.assertIn(text('Страница ') + '1' + text(' из ') + '2', page)
        self.assertIn(text('Маршруты профиля из черновика вступят в силу после применения.'), page)
        self.assertNotIn('name="route_id"', page)
        first_rows = page.split('<tbody>', 1)[1].split('</tbody>', 1)[0]
        self.assertEqual(displayed_networks(first_rows), ['203.0.113.8/32', '198.51.100.0/24', '10.0.0.0/8'])
        self.assertNotIn('youtube', first_rows)
        self.assertIn('GeoIP · private', first_rows)
        self.assertIn('return_tab=routes&amp;profile_rule=4&amp;profile_revision=profile-rev', first_rows)
        self.assertNotIn('0.0.0.0/0', first_rows)
        later_rows = next_page.split('<tbody>', 1)[1].split('</tbody>', 1)[0]
        self.assertEqual(displayed_networks(later_rows), ['172.16.0.0/12', '0.0.0.0/0'])
        self.assertNotIn('Regular', later_rows)
        self.assertNotIn('<tfoot>', page)
        self.assertNotIn('Old scenario route', later_rows)
        filtered = selected.split('<tbody>', 1)[1].split('</tbody>', 1)[0]
        self.assertIn('198.51.100.0/24', filtered)
        self.assertNotIn('youtube', filtered)
        self.assertNotIn('Regular', filtered)
        domain_rows = domain_search.split('<tbody>', 1)[1].split('</tbody>', 1)[0]
        self.assertFalse(displayed_networks(domain_rows))
        self.assertEqual(displayed_networks(ip_search), ['172.16.0.0/12'])
        self.assertNotIn(text('Маршруты профиля проверяются внутри контейнера.'), routeros)
        self.assertNotIn('profile_scenario=', routeros)

    def test_routeros_labels_only_the_managed_capture_route_with_the_applied_scenario(self):
        from client_policy import TABLE, TAG
        from configuration_draft import applied as applied_scope

        capture = {'dst-address': '0.0.0.0/0', 'comment': TAG, 'routing-table': TABLE, 'active': True}
        main_default = {'dst-address': '0.0.0.0/0', 'routing-table': 'main', 'active': True}
        active = {'proxy': {'name': 'Sweden'}, 'source_label': 'Sweden', 'provider_profile': {'rules': []}}
        settings = {'main_proxy': 'CHANNEL-Sweden'}
        snapshot = {'live': True, 'routes': [capture, main_default]}
        with patch.object(router_routes, 'snapshot', return_value=snapshot), \
                patch.object(router_routes, 'target_choices', return_value=['SELECTOR']), \
                patch.object(router_routes, 'read_targets', return_value={}), \
                patch('configuration_draft.applied', wraps=applied_scope) as applied, \
                patch('routing_panel.read_settings', return_value=settings), \
                patch('provider_priority.active_profile', return_value=active), \
                patch.object(service_network_policy, 'draft_rules', return_value=[]), \
                patch('transit_mode.capture_mode', return_value='main'), \
                patch('route_draft_ui.render', return_value=('', '')):
            page = routes.render_table({})
            applied.assert_called_once()
        row = page.split('<td>0.0.0.0/0</td>', 1)[1].split('</tr>', 1)[0]
        self.assertIn('profile_scenario=Sweden', row)
        self.assertIn(f'<td>{text("Через контейнер")}</td>', row)
        self.assertIn(f'<td data-route-state>{text("Активен")}</td>', row)
        self.assertIn(f'<td>{text("Защищён")}</td>', row)

    def test_container_shows_an_ordinary_non_direct_default_route(self):
        settings = {'quick_scenario': 'scenario-4', 'scenario_profiles': {
            'scenario-4': {'name': 'Custom & routing', 'fallback': 'REJECT'},
        }}
        with patch('routing_panel.read_settings', return_value=settings), \
                patch.object(router_routes, 'profile_match_routes', return_value=None), \
                patch.object(service_network_policy, 'draft_rules', return_value=[]):
            page = routes.render_table({'route_view': ['container'], 'q': ['0.0.0.0/0']})
        self.assertIn('<td>0.0.0.0/0</td>', page)
        self.assertIn('edit=scenario-4', page)
        self.assertIn('Custom &amp; routing</a>', page)
        self.assertIn(f'<td>{text("Блокировать (REJECT)")}</td>', page)

    def test_transport_bound_conditions_are_rules_not_network_routes(self):
        from service_rule_conditions import parse
        from service_routes_panel import matching_services

        subnet = '203.0.113.0/24'
        restricted = parse('AND,((IP-CIDR,31.131.253.250/32,no-resolve),(NETWORK,tcp),(DST-PORT,993))')
        mixed = parse(f'OR,((IP-CIDR,{subnet}),(AND,((IP-CIDR,198.51.100.0/24),(DST-PORT,443))))')
        only_source = parse('SRC-IP-CIDR,198.51.100.0/24')
        items = [
            {'id': 'mail', 'name': 'TCP-only rule', 'target': 'REJECT', 'conditions': restricted},
            {'id': 'source', 'name': 'Client network', 'target': 'TRANSIT', 'conditions': only_source},
            {'id': 'mixed', 'name': 'Mixed', 'target': 'SELECTOR', 'conditions': mixed},
            {'id': 'all', 'name': 'Whole subnet', 'target': 'SELECTOR', 'networks': [subnet]},
            {'id': 'legacy', 'name': 'Legacy port rule', 'target': 'TRANSIT', 'networks': ['198.51.100.32/28'],
             'port_matches': [{'protocol': 'udp', 'ports': '443'}]},
        ]
        with patch.object(service_network_policy, 'draft_rules', return_value=items), \
                patch.object(router_routes, 'profile_match_routes', return_value=None), \
                patch('quick_report.service_destinations', return_value=set()), \
                patch.object(router_routes, 'read_targets', return_value={}):
            page = routes.render_table({'route_view': ['container']})
            self.assertEqual(routes.container_route_count(), 1)
        rows = page.split('<tbody>', 1)[1].split('</tbody>', 1)[0]
        self.assertEqual(displayed_networks(rows), [subnet])
        for name in ('TCP-only rule', 'Client network', 'Legacy port rule'):
            self.assertNotIn(name, page)
        self.assertEqual(matching_services(items, '31.131.253.250'), items[:1])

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
             patch.object(router_routes, 'read_targets', return_value={}), \
             patch('network_priority.CANDIDATE', Path(__file__)), \
             patch.object(routes, '_CONTAINER_TOTALS', {}), \
             patch.object(router_routes, 'route_count', return_value=2):
            view = {'route_view': ['container']}
            cold = routes.render_table(view)
            self.assertIn('<span data-container-route-total="">—</span>', cold)
            self.assertEqual(routes.container_route_count(), 31)
            self.assertEqual(routes.container_route_count(selected='first'), 9)
            self.assertEqual(routes.container_route_count(selected='second'), 22)
            self.assertEqual(routes.container_route_count(selected='second', query='198.51.100.0/29'), 8)
            first = routes.render_table(view)
            second = routes.render_table({**view, 'page': ['900']})
            selected = routes.render_table({**view, 'rule': ['second'], 'q': ['198.51.100.0/29']})
            metrics = panel_layout.metrics(0, 0, lambda: (0, 0), lambda: [])

        expected = first_nets[1:] + second_nets
        self.assertEqual(displayed_networks(first), expected[:25])
        self.assertEqual(displayed_networks(second), expected[25:])
        self.assertEqual(displayed_networks(selected), second_nets[:8])
        self.assertIn('<span data-container-route-total="31">31</span>', first)
        self.assertIn('<span data-container-route-total="8">8</span>', selected)
        self.assertIn('<strong>2 / <span data-container-route-total="31">31</span></strong>', metrics)
