import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

from vpn_connection_overrides import merge_overrides, remaining_conflicts


class ConnectionOverridesTest(unittest.TestCase):
    def test_nested_changes_are_independent_and_conflicts_use_json_pointers(self):
        baseline = {'name': 'Node', 'type': 'vless', 'udp': False, 'quote/~': {'value': 0},
                    'extension': {'remove': 0, 'keep': {'enabled': False}}, 'alpn': ['h2']}
        local = {**baseline, 'udp': 0, 'quote/~': {'value': 1},
                 'extension': {'keep': {'enabled': False}}, 'alpn': []}
        provider = {**baseline, 'quote/~': {'value': 2},
                    'extension': {'remove': 1, 'keep': {'enabled': False}, 'new': [0, False]}}

        effective, conflicts = merge_overrides(baseline, local, provider)

        self.assertIs(type(effective['udp']), int)
        self.assertEqual(effective['quote/~'], {'value': 1})
        self.assertEqual(effective['alpn'], [])
        self.assertEqual(effective['extension'], {'keep': {'enabled': False}, 'new': [0, False]})
        self.assertEqual(conflicts, ['/quote~1~0/value', '/extension/remove'])
        self.assertEqual(remaining_conflicts(conflicts, provider,
                         {**effective, 'quote/~': {'value': 2}}), ['/extension/remove'])

    def test_unrelated_refresh_does_not_clear_an_unresolved_conflict(self):
        baseline = {'type': 'ss', 'password': 'provider-previous', 'port': 443}
        effective = {**baseline, 'password': 'local'}
        incoming = {**baseline, 'port': 8443}

        merged, conflicts = merge_overrides(baseline, effective, incoming, ['/password'])

        self.assertEqual(merged, {**incoming, 'password': 'local'})
        self.assertEqual(conflicts, ['/password'])

    def test_protocol_change_does_not_mix_fields_from_two_protocols(self):
        baseline = {'type': 'ss', 'password': 'provider'}
        effective = {**baseline, 'password': 'local'}
        incoming = {'type': 'vless', 'uuid': 'synthetic-id'}

        merged, conflicts = merge_overrides(baseline, effective, incoming)

        self.assertEqual(merged, effective)
        self.assertEqual(conflicts, ['/type'])


if __name__ == '__main__':
    unittest.main()
