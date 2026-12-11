from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import sys
import tempfile
from threading import Event
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

import scheduler
from vpn_profile_runtime import _selection_task


KEY = 'pool-profile-test'


def task(name='Auto'):
    policy = {
        'probe': {'url': 'https://probe.test/path?secret=hidden', 'interval_seconds': 30,
                  'timeout_seconds': 1.5, 'mode': 'burst'},
        'expected': 1, 'cost_by_tag': {}, 'baselines_ms': [], 'max_rtt_ms': 250,
        'tolerance': 0.1, 'fallback_tag': 'edge',
    }
    return _selection_task(name, policy, ['edge'], 4)


def measure(template, inputs):
    if template == 'profile_probe':
        return {'success': True, 'successful_count': 1, 'failed_count': 0, 'time_ms': 27,
                'results': {'edge': {'success': True, 'time_ms': 27}}}
    return {'success': True, 'selected_count': 1, 'changed': True, 'selected': ['edge']}


class ProfileSchedulerTests(unittest.TestCase):
    def setUp(self):
        root = self.enterContext(tempfile.TemporaryDirectory())
        self.enterContext(patch.object(scheduler, 'FILE', Path(root) / 'tasks.json'))
        self.enterContext(patch.object(scheduler, 'write', side_effect=Path.write_bytes))
        self.workers = self.enterContext(ThreadPoolExecutor(max_workers=3))
        self.engine = scheduler.Scheduler()

    def worker(self, execute, next_delay, name='Auto'):
        stopped = Event()
        future = self.workers.submit(self.engine.run_profile, KEY, task(name), execute, next_delay,
                                     lambda: not stopped.is_set())

        def finish():
            stopped.set()
            with self.engine.lock:
                if KEY in self.engine.profile_tasks:
                    self.engine.profile_tasks[KEY][1].set()
            future.result(timeout=3)

        self.addCleanup(finish)
        return future

    def wait_result(self):
        deadline = time.monotonic() + 2
        while time.monotonic() < deadline:
            snapshot = self.engine.snapshot()
            if KEY in snapshot['latest'] and KEY not in snapshot['profile_running']:
                return snapshot
            time.sleep(0.005)
        self.fail('Profile worker did not publish its result')

    def test_force_once_without_editing_or_persisting_the_task(self):
        waiting, proceed, measuring, finish = Event(), Event(), Event(), Event()
        calls = []

        def later():
            waiting.set()
            proceed.wait(2)
            return 60

        def execute(template, inputs):
            calls.append((template, inputs.get('force')))
            measuring.set()
            finish.wait(2)
            return measure(template, inputs)

        self.worker(execute, later)
        self.addCleanup(finish.set)
        self.addCleanup(proceed.set)
        self.assertTrue(waiting.wait(2))
        for action in ('save', 'delete', 'set_enabled'):
            with self.assertRaises(ValueError):
                self.engine.change({'action': action, 'id': KEY, 'revision': 1, 'task': task()})
        request = {'action': 'run', 'id': KEY}
        self.assertEqual(self.engine.change(request), KEY)
        self.assertEqual(self.engine.snapshot()['manual'], [KEY])
        with self.assertRaises(ValueError):
            self.engine.change(request)
        proceed.set()
        self.assertTrue(measuring.wait(2))
        self.assertEqual(self.engine.snapshot()['profile_running'], [KEY])
        with self.assertRaises(ValueError):
            self.engine.change(request)
        finish.set()
        snapshot = self.wait_result()
        self.assertEqual(calls, [('profile_probe', True), ('profile_rank', None)])
        self.assertEqual(snapshot['manual'], [])
        self.assertTrue(snapshot['tasks'][KEY]['profile_pool'])
        self.assertEqual(snapshot['tasks'][KEY]['profile_tags'], ['edge'])
        self.assertNotIn('secret', str(snapshot))
        self.assertNotIn('force', snapshot['tasks'][KEY]['steps'][0]['inputs'])
        self.assertEqual(snapshot['latest'][KEY]['steps'][1]['output']['selected'], ['edge'])
        self.assertEqual(snapshot['published'][KEY]['edge']['time_ms'], 27)
        self.assertEqual(snapshot['published_steps'][KEY]['probe'], snapshot['published'][KEY])
        self.assertFalse(scheduler.FILE.exists())

    def test_cannot_inject_profile_steps_into_an_ordinary_task(self):
        for step in task()['steps']:
            with self.assertRaises(ValueError):
                self.engine.change({'action': 'save', 'task': {**task(), 'steps': [{**step, 'next': ''}]}})
        self.assertFalse(scheduler.FILE.exists())

    def test_replacement_does_not_run_the_old_rank_or_erase_current_results(self):
        started, release = Event(), Event()

        def blocked(template, inputs):
            started.set()
            release.wait(2)
            return measure(template, inputs)

        old = Mock(side_effect=blocked)
        previous = self.worker(old, lambda: 0)
        self.addCleanup(release.set)
        self.assertTrue(started.wait(2))
        self.assertIsNone(self.engine.snapshot()['running'])
        replacement = Mock(side_effect=measure)
        self.worker(replacement, lambda: 60 if replacement.called else 0, name='New')
        self.wait_result()
        release.set()
        previous.result(timeout=2)
        self.assertEqual(old.call_count, 1)
        self.assertEqual(replacement.call_count, 2)
        self.assertNotIn('force', replacement.call_args_list[0].args[1])
        snapshot = self.engine.snapshot()
        self.assertEqual(snapshot['tasks'][KEY]['name'], 'New')
        self.assertIn(KEY, snapshot['published'])

    def test_probe_exception_skips_rank_and_still_publishes_the_error(self):
        execute = Mock(side_effect=OSError('probe failed'))
        self.worker(execute, lambda: 0)
        trace = self.wait_result()['latest'][KEY]['steps']
        self.assertEqual(len(trace), 1)
        self.assertEqual(trace[0]['error'], 'probe failed')
        self.assertEqual(trace[0]['next'], '')
        self.assertEqual(execute.call_count, 1)

    def test_completed_check_with_no_healthy_servers_runs_fallback_then_unregisters(self):
        stopped = Event()
        calls = []

        def execute(template, inputs):
            calls.append(template)
            if template == 'profile_probe':
                return {'success': False, 'failed_count': 1, 'results': {}}
            stopped.set()
            return {'success': True, 'selected': ['edge']}

        self.engine.run_profile(KEY, task(), execute, lambda: 0, lambda: not stopped.is_set() and len(calls) < 2)
        self.assertEqual(calls, ['profile_probe', 'profile_rank'])
        snapshot = self.engine.snapshot()
        for field in ('tasks', 'latest', 'published', 'published_steps', 'manual', 'profile_running'):
            self.assertNotIn(KEY, snapshot[field])
        with self.assertRaises(ValueError):
            self.engine.change({'action': 'run', 'id': KEY})

    def test_regular_task_can_branch_on_a_profile_result_without_saving_its_definition(self):
        probe = Mock(side_effect=measure)
        self.worker(probe, lambda: 60 if probe.called else 0)
        self.wait_result()
        source = {'task': KEY, 'step': 'probe', 'channel': 'edge'}
        condition = {'output': 'time_ms', 'op': 'lt', 'value': 100, 'reference': source, 'next': 'chosen'}
        first = {'id': 'first', 'template': 'active_scenario', 'inputs': {}, 'conditions': [condition]}
        second = {'id': 'chosen', 'template': 'active_scenario', 'inputs': {}}
        definition = {'name': 'Other', 'interval': 60, 'enabled': False, 'steps': [first, second]}
        key = self.engine.change({'action': 'save', 'task': definition})
        self.assertEqual(list(self.engine.read()), [key])
        self.engine.change({'action': 'run', 'id': key})
        queue = SimpleNamespace(stop=Event())

        def regular(*args):
            queue.stop.set()
            return {'scenario': 'ordinary'}

        with patch.object(scheduler, 'execute_template', side_effect=regular):
            self.engine._loop(queue, None)
        trace = self.engine.snapshot()['latest'][key]['steps']
        self.assertEqual([row['step'] for row in trace], ['first', 'chosen'])
