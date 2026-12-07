"""Subscription usage and routing actions for the scheduler."""

from datetime import datetime, timezone
import re
import time

import proxy_manager
from vpn_balancers import connection_members, fallback_chain
from vpn_subscriptions import DEFAULT_USAGE_INTERVAL, refresh_usage, usage_interval


_STATUS_FIELDS = ('known', 'limit_reached', 'expired', 'ended', 'usable')
_CHANNEL_SLUG = re.compile(r'[^A-Za-z0-9_-]+')


def _counter(usage, key):
    value = usage.get(key)
    if type(value) is int and 0 <= value <= 2**63 - 1:
        return value
    return None


def _subscription_status(subscription, now):
    if not isinstance(subscription, dict):
        return _usage_status(None, now)
    usage = subscription.get('usage')
    updated = subscription.get('usage_updated') or subscription.get('updated')
    if not isinstance(usage, dict) or not isinstance(updated, str):
        return _usage_status(None, now)
    try:
        timestamp = datetime.strptime(updated, '%Y-%m-%d %H:%M UTC').replace(tzinfo=timezone.utc).timestamp()
    except ValueError:
        return _usage_status(None, now)
    interval = usage_interval(subscription) or DEFAULT_USAGE_INTERVAL
    if type(interval) is not int or interval < 1 or not 0 <= now - timestamp < 2 * interval * 60:
        return _usage_status(None, now)
    return _usage_status(usage, now)


def _usage_status(usage, now):
    result = dict.fromkeys(_STATUS_FIELDS, False)
    if not isinstance(usage, dict):
        return result
    upload, download, limit, expiry = (_counter(usage, key) for key in ('upload', 'download', 'total', 'expire'))
    used = upload + download if upload is not None and download is not None else None
    limit_known = limit == 0 or (limit is not None and used is not None)
    limit_reached = limit_known and limit > 0 and used >= limit
    expired = expiry is not None and 0 < expiry <= now
    ended = limit_reached or expired
    known = limit_known and expiry is not None
    result.update(known=known, limit_reached=limit_reached, expired=expired, ended=ended,
                  usable=known and not ended)
    result.update({key: value for key, value in (
        ('used_bytes', used), ('limit_bytes', limit), ('expires_at', expiry),
    ) if value is not None})
    if limit_known and limit > 0:
        remaining = max(limit - used, 0)
        result['remaining_bytes'] = remaining
        result['remaining_mib'] = remaining // (1024 * 1024)
    if expiry:
        result['remaining_seconds'] = max(expiry - int(now), 0)
    return result


def status(subscription_id, *, queue):
    _, usage = refresh_usage(subscription_id, commit_lock=queue.mutation_lock)
    return _usage_status(usage, time.time())


def _channel(name):
    # Match the group name emitted by build-service-routes.py.
    return 'CHANNEL-' + _CHANNEL_SLUG.sub('-', name).strip('-')


def _balancer_subscriptions(db, nodes):
    groups = db.get('balancers', {})
    subscriptions = db.get('subscriptions', {})
    result = {}
    for route, group in groups.items():
        try:
            fallback, terminal = fallback_chain(groups, route, group.get('failure', 'REJECT'))
        except ValueError:
            continue
        # DIRECT is used only when the subscription's VPN servers fail. The
        # shared LOADBALANCE fallback can introduce unrelated subscriptions.
        if terminal not in {'DIRECT', 'REJECT'}:
            continue
        subscription_members, explicit_nodes = set(), set()
        for key in (route, *fallback):
            for member in groups[key].get('members', ()):
                kind, _, value = member.partition(':')
                if kind == 'sub':
                    subscription_members.add(value)
                elif kind == 'node':
                    explicit_nodes.add(value)
        owners = subscription_members | {nodes.get(name, {}).get('subscription') for name in explicit_nodes}
        if len(owners) == 1 and (owner := next(iter(owners))) in subscriptions:
            names = (name for name, node in nodes.items() if not node.get('stale') and
                     (name in explicit_nodes or node.get('subscription') in subscription_members))
            result[route] = (owner, set(names))
    return result


def _enabled_nodes(db, nodes):
    overrides = db.get('balance_overrides', {})
    return {name for name, node in nodes.items() if not node.get('stale')
            and overrides.get(name, node.get('balance', True))}


def switch(source_subscription, target_subscription, target_route, *, queue):
    """Change the configured main route if the guarded subscription handover still applies."""
    from configuration_draft import applied, status as draft_status
    from routing_panel import api_json, global_info, read_settings
    from task_templates import change_main_route

    if source_subscription == target_subscription:
        raise ValueError('Выберите разные основную и резервную подписки.')
    with queue.mutation_lock, applied():
        db = proxy_manager.read()
        selector = global_info()
        current = selector.get('now')
        if not current or current not in selector.get('all', ()):
            raise ValueError('Mihomo не вернул текущий основной маршрут.')

        nodes = {node['proxy']['name']: node for node in db['nodes']}
        balancers = _balancer_subscriptions(db, nodes)
        owner, reserve_nodes = balancers.get(target_route, (None, set()))
        if owner != target_subscription or target_route not in selector['all']:
            raise ValueError('Резервный балансировщик недоступен или относится к другой подписке.')
        channel_owners = {_channel(name).removeprefix('CHANNEL-'): node.get('subscription') for name, node in nodes.items()}
        enabled = {_channel(name).removeprefix('CHANNEL-') for name in _enabled_nodes(db, nodes) & reserve_nodes}
        proxies = api_json('/proxies').get('proxies', {})
        reserve_members = connection_members(target_route, proxies)
        if (not enabled.intersection(reserve_members)
                or any(channel_owners.get(member) != target_subscription for member in reserve_members)):
            raise ValueError('Резервный балансировщик недоступен или относится к другой подписке.')

        saved = read_settings(current)['main_proxy']
        if current == saved == target_route:
            return True
        if current != saved:
            return False
        if current.startswith('CHANNEL-'):
            if channel_owners.get(current.removeprefix('CHANNEL-')) != source_subscription:
                return False
        elif (current not in proxies or balancers.get(current, (None, ()))[0] != source_subscription
              or any(channel_owners.get(member) != source_subscription
                     for member in connection_members(current, proxies))):
            return False
        if draft_status()['pending']:
            raise ValueError('Смена маршрута прервана из-за черновика конфигурации.')

        now = time.time()
        subscriptions = db.get('subscriptions', {})
        source = _subscription_status(subscriptions.get(source_subscription, {}), now)
        reserve = _subscription_status(subscriptions.get(target_subscription, {}), now)
        if not source['ended'] or not reserve['usable']:
            return False
        return change_main_route(target_route)['success']


def set_state(subscription, enabled, *, queue):
    """Apply the subscription servers' VPN balance state and confirm Mihomo loaded it."""
    from configuration_draft import applied, status as draft_status
    from routing_panel import api_json
    from vpn_clients import LOCK as clients_lock

    with queue.mutation_lock, applied(), clients_lock:
        db = proxy_manager.read()
        sub = db.get('subscriptions', {}).get(subscription)
        if sub is None:
            raise ValueError('Подписка не найдена.')
        nodes = {node['proxy']['name']: node for node in db['nodes'] if node.get('subscription') == subscription
                 and (not enabled or (not node.get('stale') and not node.get('replacement_for')))}
        if enabled and not nodes:
            raise ValueError('У подписки нет серверов, которые можно включить.')

        channels = {_channel(name) for name in nodes}
        overrides = db.get('balance_overrides', {})
        saved = all(bool(overrides.get(name, node.get('balance', True))) == enabled for name, node in nodes.items())

        def loaded():
            if not channels:
                return True
            try:
                configured = api_json('/proxies/LOADBALANCE')['all']
                if not isinstance(configured, list):
                    raise ValueError('Некорректный состав LOADBALANCE')
                members = set(configured)
            except (OSError, KeyError, TypeError, ValueError) as error:
                raise ValueError('Mihomo не подтвердил состояние серверов подписки.') from error
            return channels <= members if enabled else not channels & members

        def confirm():
            if not loaded():
                raise ValueError('Mihomo не подтвердил состояние серверов подписки.')

        already_applied = saved and loaded()
        if already_applied and bool(sub.get('balance_paused')) == (not enabled):
            return {'success': True}
        if draft_status()['pending']:
            raise ValueError('Изменение подписки прервано из-за черновика конфигурации.')
        proxy_manager.set_balance_many([] if already_applied else nodes, enabled, subscription=subscription,
                                       verify=confirm)
        return {'success': True}
