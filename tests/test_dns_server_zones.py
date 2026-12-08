import json
from pathlib import Path
import sys
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import dns_forwarder
import dns_panel


def server(name, *, zones=None, enabled=True):
    row = {'id': name, 'name': name, 'address': '192.0.2.1', 'route': 'DIRECT', 'enabled': enabled}
    if zones is not None:
        row['zones'] = zones
    return row


class DnsServerZonesTests(unittest.TestCase):
    def test_scoped_servers_are_selected_by_longest_zone_and_row_order(self):
        default = server('default')
        regional = server('regional', zones=['ru'])
        first = server('first', zones=['company.ru'])
        backup = server('backup', zones=['company.ru'])
        disabled = server('ignored', zones=['example.company.ru'], enabled=False)
        settings = {'servers': [regional, default, first, disabled, backup]}
        self.assertEqual(dns_forwarder.upstreams(settings, 'example.company.ru'), [first, backup])
        self.assertEqual(dns_forwarder.upstreams(settings, 'ru'), [regional])
        self.assertEqual(dns_forwarder.upstreams(settings, 'notcompany.ru'), [regional])
        self.assertEqual(dns_forwarder.upstreams(settings, 'company.ru.example'), [default])

    def test_form_normalizes_suffixes_and_keeps_zone_servers_out_of_bootstrap(self):
        rows = [server('regional', zones=['.RU', '+.su', 'рф', 'ru']), server('default')]
        rows[0]['address'] = '192.0.2.2'
        with patch.object(dns_panel, 'route_ports', return_value={'SELECTOR': 11080}):
            settings = dns_panel.parse_settings({'servers': [json.dumps(rows)]})
        self.assertEqual(settings['servers'][0]['zones'], ['ru', 'su', 'xn--p1ai'])
        self.assertEqual(dns_panel.bootstrap_servers(settings), ['192.0.2.1'])
        for invalid in [['https://example.test'], [''], 'com', [None]]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                dns_panel.parse_zones(invalid)

    def test_candidate_maps_zones_to_forwarder_and_restores_policy_when_cleared(self):
        base = ('dns:\n  nameserver-policy:\n'
                '    # SERVICE REJECT DNS nameserver-policy BEGIN\n'
                '    "rule-set:blocked": "rcode://name_error"\n'
                '    # SERVICE REJECT DNS nameserver-policy END\n'
                '    "rule-set:legacy": "1.1.1.1"\n')
        rows = [server('regional', zones=['ru', 'su']), server('ignored', zones=['test'], enabled=False)]
        applied = dns_panel.with_server_zones(base, rows)
        self.assertIn('"+.ru": "tcp://127.0.0.1:1054"', applied)
        self.assertLess(applied.index('rule-set:blocked'), applied.index('+.ru'))
        self.assertLess(applied.index('+.su'), applied.index('rule-set:legacy'))
        self.assertNotIn('+.test', applied)
        self.assertEqual(dns_panel.with_server_zones(applied, rows), applied)
        self.assertEqual(dns_panel.with_server_zones(applied, []), base)
