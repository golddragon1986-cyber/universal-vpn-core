import json
import sys
import tempfile
from copy import deepcopy
from pathlib import Path
import unittest
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

from scheduler import Scheduler, run, validate


def example():
    check = {'id': 'probe', 'template': 'check', 'inputs': {'address': 'https://example.net/',
             'channel': 'vpn-a', 'timeout_seconds': 3, 'retries': 1}, 'conditions': [
                 {'output': 'success', 'op': 'eq', 'value': False, 'next': 'reserve'},
                 {'output': 'time_ms', 'op': 'gt', 'value': 100, 'next': 'slow'},
             ]}
    reserve = {'id': 'reserve', 'template': 'channel', 'inputs': {'channel': 'vpn-b'}}
    slow = {'id': 'slow', 'template': 'scenario', 'inputs': {'scenario': 'outside-ru'}}
    return {'name': 'VPN task', 'interval': 60, 'enabled': False, 'steps': [check, reserve, slow]}


class SchedulerTaskTest(unittest.TestCase):
    def test_uses_the_first_matching_branch_and_passes_step_inputs(self):
        task = validate(example())
        execute = Mock(side_effect=[{'success': False, 'time_ms': 120}, {'success': True}])
        self.assertEqual([row['step'] for row in run(task, execute)], ['probe', 'reserve'])
        self.assertEqual(execute.call_args_list, [call('check', task['steps'][0]['inputs']),
                                                 call('channel', {'channel': 'vpn-b'})])

    def test_uses_numeric_condition_or_fallback(self):
        task = validate(example())
        execute = Mock(side_effect=[{'success': True, 'time_ms': 120}, {'success': True, 'job_id': 9}])
        self.assertEqual([row['step'] for row in run(task, execute)], ['probe', 'slow'])
        self.assertEqual(len(run(task, Mock(return_value={'success': True, 'time_ms': 19}))), 1)

    def test_failed_step_can_take_the_failure_branch(self):
        task = validate(example())
        trace = run(task, Mock(side_effect=[TimeoutError('timed out'), {'success': True}]))
        self.assertEqual(trace[0]['output'], {'success': False, 'time_ms': -1})
        self.assertEqual(trace[1]['step'], 'reserve')

    def test_rejects_bad_transitions_and_conditions(self):
        for edits in [{'next': 'missing'}, {'next': 'probe'}, {'conditions': [
                {'output': 'success', 'op': 'gt', 'value': True, 'next': 'reserve'}]}]:
            task = deepcopy(example())
            task['steps'][0].update(edits)
            with self.subTest(edits=edits), self.assertRaises(ValueError):
                validate(task)

    def test_saves_and_schedules_manual_runs_with_revision_checks(self):
        scheduler = Scheduler()
        with tempfile.TemporaryDirectory() as directory:
            file = Path(directory) / 'tasks.json'
            with patch('scheduler.FILE', file), patch('scheduler.write', Path.write_bytes):
                key = scheduler.change({'action': 'save', 'task': example()})
                self.assertEqual(json.loads(file.read_bytes())[key]['revision'], 1)
                scheduler.change({'action': 'run', 'id': key})
                self.assertEqual(scheduler.snapshot()['manual'], [key])
                with self.assertRaises(ValueError):
                    scheduler.change({'action': 'delete', 'id': key, 'revision': 0})
                scheduler.change({'action': 'delete', 'id': key, 'revision': 1})
                self.assertEqual(scheduler.snapshot()['tasks'], {})
                self.assertEqual(scheduler.snapshot()['manual'], [])
