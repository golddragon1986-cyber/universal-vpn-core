import sys
import unittest
from contextlib import ExitStack
from pathlib import Path
from unittest.mock import Mock, patch
from urllib.parse import parse_qs

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'vendor/panel/panel'))

from task_templates import apply_scenario, change_main_route, change_scenario


class TaskTemplatesTest(unittest.TestCase):
    def test_channel_switch_uses_the_normal_routing_action(self):
        for route in ['CHANNEL-new', 'DIRECT', 'LOADBALANCE', 'BAL-test']:
            with (self.subTest(route=route),
                  patch('routing_panel.global_info', return_value={'now': 'CHANNEL-old'}),
                  patch('routing_panel.handle_routing_action') as apply):
                self.assertEqual(change_main_route(route), {'success': True})
                apply.assert_called_once_with({'main_proxy': [route]})

    def test_same_channel_needs_no_reload(self):
        for route in ['CHANNEL-current', 'DIRECT', 'LOADBALANCE', 'BAL-test']:
            with (self.subTest(route=route),
                  patch('routing_panel.global_info', return_value={'now': route}),
                  patch('routing_panel.read_settings', return_value={'main_proxy': route}),
                  patch('routing_panel.handle_routing_action') as apply):
                self.assertEqual(change_main_route(route), {'success': True})
                apply.assert_not_called()

    def test_same_live_route_repairs_a_different_saved_route(self):
        with (patch('routing_panel.global_info', return_value={'now': 'CHANNEL-current'}),
              patch('routing_panel.read_settings', return_value={'main_proxy': 'DIRECT'}),
              patch('routing_panel.handle_routing_action') as apply):
            self.assertEqual(change_main_route('CHANNEL-current'), {'success': True})
            apply.assert_called_once_with({'main_proxy': ['CHANNEL-current']})

    def test_channel_failure_is_reported_to_task(self):
        with (patch('routing_panel.global_info', return_value={'now': 'CHANNEL-old'}),
              patch('routing_panel.handle_routing_action', side_effect=RuntimeError)):
            self.assertEqual(change_main_route('CHANNEL-missing'), {'success': False})

    def test_scenario_switch_is_one_queue_transaction(self):
        from manage_ru_blocked import execute_queued_action

        queue = Mock()
        queue.submit.return_value = 81
        with patch('routing_panel.read_settings', return_value={'quick_scenario': 'all'}):
            self.assertEqual(change_scenario('outside-ru', queue=queue), {'job_id': 81})
        payload = queue.submit.call_args.args[1]
        self.assertEqual(parse_qs(payload['body'])['scenario'], ['outside-ru'])
        report, before_apply, after_commit = Mock(), Mock(), Mock()
        with patch('task_templates.apply_scenario', return_value='applied') as apply:
            self.assertEqual(execute_queued_action({**payload, '_job_id': 81, '_progress': report,
                                                    '_before_task_scenario_apply': before_apply,
                                                    '_after_commit': after_commit}), 'applied')
        apply.assert_called_once_with('outside-ru', report, job_id=81, before_apply=before_apply, after_commit=after_commit)

    def test_paired_transition_queues_one_job_with_the_checked_origin(self):
        from manage_ru_blocked import execute_queued_action

        queue = Mock()
        queue.submit.return_value = 81
        route = 'BAL-backup'
        with patch('routing_panel.read_settings', return_value={'quick_scenario': 'all'}):
            self.assertEqual(change_scenario('outside-ru', queue=queue, route=route, source_scenario='all'),
                             {'job_id': 81})
        queue.submit.assert_called_once()
        payload = queue.submit.call_args.args[1]
        self.assertEqual(payload['failover_transition'], {'route': route, 'source_scenario': 'all'})
        report, before_apply, after_commit = Mock(), Mock(), Mock()
        with patch('task_templates.apply_scenario', return_value='applied') as apply:
            execute_queued_action({**payload, '_job_id': 81, '_progress': report,
                                   '_before_task_scenario_apply': before_apply, '_after_commit': after_commit})
        apply.assert_called_once_with('outside-ru', report, job_id=81, before_apply=before_apply,
                                      after_commit=after_commit, route=route, source_scenario='all')

    def test_paired_transition_skips_queue_if_scenario_and_route_are_applied(self):
        route = 'BAL-backup'
        queue = Mock()
        with (patch('routing_panel.read_settings', return_value={'quick_scenario': 'outside-ru', 'main_proxy': route}),
              patch('routing_panel.global_info', return_value={'now': route})):
            self.assertEqual(change_scenario('outside-ru', queue=queue, route=route, source_scenario='all'),
                             {'success': True})
        queue.submit.assert_not_called()

    def test_paired_transition_rejects_changed_origin_and_pending_draft(self):
        for scenario, pending in [('custom', False), ('all', True)]:
            before_apply = Mock()
            with (self.subTest(scenario=scenario, pending=pending),
                  patch('routing_panel.read_settings', return_value={'quick_scenario': scenario}),
                  patch('configuration_draft.status', return_value={'pending': pending}),
                  patch('configuration_draft.stage') as stage, patch('configuration_draft.apply') as apply,
                  self.assertRaises(ValueError)):
                apply_scenario('outside-ru', Mock(), job_id=81, before_apply=before_apply, after_commit=Mock(),
                               route='BAL-backup', source_scenario='all')
            before_apply.assert_not_called()
            stage.assert_not_called()
            apply.assert_not_called()

    def test_paired_transition_requires_confirmation_of_the_applied_route(self):
        def finish(*args, finalize, **kwargs):
            finalize()

        with (patch('routing_panel.read_settings', side_effect=[
                  {'quick_scenario': 'all'}, {'quick_scenario': 'outside-ru', 'main_proxy': 'BAL-backup'}]),
              patch('routing_panel.global_info', return_value={'now': 'BAL-original'}),
              patch('configuration_draft.status', return_value={'pending': False}),
              patch('configuration_draft.stage', return_value={'revision': 7}),
              patch('configuration_draft.apply', side_effect=finish),
              patch('configuration_draft.load', return_value={'applying_job': 81}),
              self.assertRaisesRegex(RuntimeError, 'не подтвердила')):
            apply_scenario('outside-ru', Mock(), job_id=81, before_apply=Mock(), after_commit=Mock(),
                           route='BAL-backup', source_scenario='all')

    def test_scenario_switch_leaves_an_existing_draft_alone(self):
        before_apply = Mock()
        with (patch('routing_panel.read_settings', return_value={'quick_scenario': 'all'}),
              patch('configuration_draft.status', return_value={'pending': True}),
              patch('configuration_draft.stage') as stage, patch('configuration_draft.apply') as apply):
            with self.assertRaises(ValueError):
                apply_scenario('outside-ru', Mock(), job_id=81, before_apply=before_apply, after_commit=Mock())
        before_apply.assert_not_called()
        stage.assert_not_called()
        apply.assert_not_called()

    def test_scenario_switch_applies_the_staged_revision(self):
        report, before_apply, after_commit = Mock(), Mock(), Mock()
        with ExitStack() as context:
            context.enter_context(patch('routing_panel.read_settings', return_value={'quick_scenario': 'all'}))
            context.enter_context(patch('configuration_draft.status', return_value={'pending': False}))
            stage = context.enter_context(patch('configuration_draft.stage', return_value={'revision': 7}))
            apply = context.enter_context(patch('configuration_draft.apply', return_value='applied'))
            self.assertEqual(apply_scenario('outside-ru', report, job_id=81, before_apply=before_apply,
                                            after_commit=after_commit), 'applied')
        before_apply.assert_called_once_with()
        self.assertEqual(parse_qs(stage.call_args.args[0])['scenario'], ['outside-ru'])
        apply.assert_called_once_with(report, after_commit, 81, 7, discard_on_failure=True)
