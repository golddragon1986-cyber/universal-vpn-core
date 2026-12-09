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


def scenario_matches(settings, scenario, route):
    from provider_priority import primary_scenario
    if primary_scenario(settings) != scenario:
        return False
    if route is None:
        return True
    from routing_panel import global_info
    return settings['main_proxy'] == route and global_info().get('now') == route


def change_scenario(scenario, *, queue, route=None, source_scenario=None):
    """Queue a scenario change, optionally coupled to a main route change."""
    from configuration_draft import applied
    from quick_scenarios import scenario_id
    from routing_panel import read_settings

    if not isinstance(scenario, str):
        raise ValueError('Неизвестный сценарий маршрутизации')
    with applied():
        settings = read_settings()
        scenario_id(scenario, settings)
        if scenario_matches(settings, scenario, route):
            return {'success': True}
        body = urlencode({'action': 'task_switch_scenario', 'scenario': scenario})
        payload = {'path': '/action', 'body': body, 'task_switch_scenario': True}
        label = 'Смена активного сценария'
        if route is not None:
            payload['failover_transition'] = {'route': route, 'source_scenario': source_scenario}
            label = 'Смена сценария и маршрута'
        job = queue.submit(label, payload)
    return {'job_id': job}


def apply_scenario(scenario, report, *, job_id, before_apply, after_commit, route=None, source_scenario=None):
    """Run within the action queue's recovery transaction."""
    import configuration_draft as draft
    from provider_priority import primary_scenario
    from quick_scenarios import scenario_id, stage as prepare
    from routing_panel import handle_routing_action, read_settings

    with draft.applied():
        settings = read_settings()
        scenario_id(scenario, settings)
        if scenario_matches(settings, scenario, route):
            return 'Сценарий уже активен.'
        if route is not None and primary_scenario(settings) != source_scenario:
            raise ValueError('Автопереключение пропущено: активный сценарий уже изменился.')
        if draft.status()['pending']:
            raise ValueError('Смена сценария прервана из-за черновика конфигурации.')

        def prepare_selection(_):
            if route is not None:
                report('Сохранение маршрута в черновик')
                handle_routing_action({'main_proxy': [route]})
            return prepare(scenario, report)

        def verify_selection():
            if not scenario_matches(read_settings(), scenario, route):
                raise RuntimeError('Панель не подтвердила смену сценария и маршрута.')

        before_apply()
        body = urlencode({'action': 'quick_scenario', 'scenario': scenario})
        staged = draft.stage(body, prepare_selection, scenario=True)
        options = {'finalize': verify_selection} if route is not None else {}
        try:
            return draft.apply(report, after_commit, job_id, staged['revision'], discard_on_failure=True, **options)
        except Exception:
            if not draft.load().get('applying_job'):
                draft.discard()
            raise
