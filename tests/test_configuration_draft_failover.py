import json
import sqlite3
import sys
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import configuration_draft as draft


class FailoverDraftTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        self.rules = root / 'rules'
        self.rules.mkdir()
        self.settings = self.rules / 'routing-settings.json'
        self.active = {'main_proxy': 'DIRECT', 'services_enabled': True, 'quick_scenario': 'blocked'}
        self.settings.write_bytes(json.dumps(self.active).encode())
        self.copies = {'scenario-1': {'base': 'blocked'}, 'scenario-2': {'base': 'whitelist'}}
        self.start_patch(patch.object(draft, 'ROOT', root))
        self.start_patch(patch('durable_io.write', side_effect=Path.write_bytes))

    def start_patch(self, patcher):
        patcher.start()
        self.addCleanup(patcher.stop)

    def stage_unrelated_route(self):
        def edit(_):
            self.write_staged_settings({**self.active, 'main_proxy': 'LOADBALANCE'})
            return 'Route staged'

        return draft.stage('action=routing_save', edit)['revision']

    def write_staged_settings(self, settings):
        self.assertTrue(draft.capture_write(self.settings, json.dumps(settings).encode()))

    def read_settings(self, path):
        return json.loads(path.read_bytes())

    def test_inactive_copies_and_scheduler_commit_leave_unrelated_route_pending(self):
        self.stage_unrelated_route()
        scheduler_raw = b'{"version":1,"tasks":{}}'

        def create():
            staged = self.read_settings(draft.state_path(self.settings))
            self.write_staged_settings({**staged, 'scenario_profiles': self.copies})
            return 'scenario-1', 'scenario-2', scheduler_raw

        self.assertEqual(draft.save_failover_group(create), ('scenario-1', 'scenario-2'))
        self.assertEqual(self.read_settings(self.settings), {**self.active, 'scenario_profiles': self.copies})
        self.assertEqual((self.rules / 'scheduler-tasks.json').read_bytes(), scheduler_raw)
        with draft.preview():
            staged = self.read_settings(draft.state_path(self.settings))
        self.assertEqual(staged, {**self.active, 'main_proxy': 'LOADBALANCE', 'scenario_profiles': self.copies})
        self.assertTrue(draft.status()['pending'])

    def test_failed_wizard_restores_previous_draft_and_its_shadow(self):
        revision = self.stage_unrelated_route()
        shadow = draft.directory() / draft.load()['files']['routing-settings.json']['file']
        database = self.rules / 'configuration-jobs.sqlite3'
        with closing(sqlite3.connect(database)) as db, db:
            db.execute('CREATE TABLE jobs (id INTEGER PRIMARY KEY, status TEXT)')
            db.execute("INSERT INTO jobs VALUES (1, 'running')")

        def create():
            staged = self.read_settings(draft.state_path(self.settings))
            self.write_staged_settings({**staged, 'quick_scenario': 'scenario-1', 'scenario_profiles': self.copies})
            return {'task': 'prepared'}

        task, staged_revision = draft.stage_failover_apply(create, revision, 1)
        self.assertEqual(task, {'task': 'prepared'})
        self.assertGreater(staged_revision, revision)
        self.assertTrue(shadow.exists())
        with draft.preview():
            self.assertEqual(self.read_settings(draft.state_path(self.settings))['quick_scenario'], 'scenario-1')
        with closing(sqlite3.connect(database)) as db, db:
            db.execute("UPDATE jobs SET status='failed' WHERE id=1")

        with draft.preview():
            restored = self.read_settings(draft.state_path(self.settings))
        self.assertEqual(restored, {**self.active, 'main_proxy': 'LOADBALANCE'})
        self.assertEqual(self.read_settings(self.settings), self.active)
        self.assertGreater(draft.status()['revision'], staged_revision)
        self.assertNotIn('rollback_draft', draft.load())


if __name__ == '__main__':
    unittest.main()
