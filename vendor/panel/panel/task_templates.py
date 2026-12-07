"""Routing actions available to tasks."""

from http.client import HTTPException
from urllib.parse import urlencode


def change_main_route(target):
    """Set the active main route and wait for the routing action to finish."""
    from configuration_draft import LOCK, VIEW
    from routing_panel import global_info, handle_routing_action, read_settings

    if not isinstance(target, str) or not target.strip() or VIEW.get() is not None:
        return {'success': False}

    try:
        with LOCK:
            current = global_info().get('now')
            if target == current and read_settings(current)['main_proxy'] == target:
                return {'success': True}
            handle_routing_action({'main_proxy': [target]})
    except (OSError, ValueError, RuntimeError, HTTPException):
        return {'success': False}
    return {'success': True}


def change_scenario(scenario, *, queue):
    """Queue a scenario change if it is still needed."""
    from configuration_draft import applied
    from quick_scenarios import scenario_id
    from routing_panel import read_settings

    if not isinstance(scenario, str):
        raise ValueError('Неизвестный сценарий маршрутизации')
    with applied():
        settings = read_settings()
        scenario_id(scenario, settings)
        if (settings.get('quick_scenario') or 'custom') == scenario:
            return {'success': True}
        body = urlencode({'action': 'task_switch_scenario', 'scenario': scenario})
        job = queue.submit('Смена активного сценария', {'path': '/action', 'body': body, 'task_switch_scenario': True})
    return {'job_id': job}


def apply_scenario(scenario, report, *, job_id, before_apply, after_commit):
    """Run within the action queue's recovery transaction."""
    import configuration_draft as draft
    from quick_scenarios import scenario_id, stage as prepare
    from routing_panel import read_settings

    with draft.applied():
        settings = read_settings()
        scenario_id(scenario, settings)
        if (settings.get('quick_scenario') or 'custom') == scenario:
            return 'Сценарий уже активен.'
        if draft.status()['pending']:
            raise ValueError('Смена сценария прервана из-за черновика конфигурации.')
        before_apply()
        body = urlencode({'action': 'quick_scenario', 'scenario': scenario})
        staged = draft.stage(body, lambda _: prepare(scenario, report), scenario=True)
        try:
            return draft.apply(report, after_commit, job_id, staged['revision'], discard_on_failure=True)
        except Exception:
            if not draft.load().get('applying_job'):
                draft.discard()
            raise
