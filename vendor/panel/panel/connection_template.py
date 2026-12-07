"""Connection checks using variables and constants supplied by a task."""

from concurrent.futures import ThreadPoolExecutor
from http.client import HTTPException
from threading import Lock
from urllib.parse import urlsplit
from weakref import WeakValueDictionary

# Mihomo parses the delay endpoint's timeout as signed 16-bit milliseconds.
MAX_TIMEOUT_SECONDS = 32
MAX_PARALLEL = 30
DEFAULT_PARALLEL = 3
_PROBE_LOCKS = WeakValueDictionary()
_LOCKS_GUARD = Lock()


def _is_http_address(address):
    if not isinstance(address, str) or any(char.isspace() or ord(char) < 32 or ord(char) == 127 for char in address):
        return False
    try:
        url = urlsplit(address)
        return (url.scheme in {'http', 'https'} and bool(url.hostname) and url.username is None
                and '#' not in address and (url.port is None or 1 <= url.port <= 65535))
    except ValueError:
        return False


def run(address, channel, *, timeout_seconds, retries, probe, channel_only=True):
    """Use task inputs once and return the first success or the final failure."""
    failure = {'success': False, 'time_ms': -1}
    if not _is_http_address(address) or not isinstance(channel, str) or not channel.strip():
        return failure
    if type(timeout_seconds) is not int or not 1 <= timeout_seconds <= MAX_TIMEOUT_SECONDS:
        return failure
    if type(retries) is not int or retries < 0:
        return failure

    # Mihomo records the last result for each channel and URL. Keep another
    # invocation from replacing that entry while its outcome is being read.
    with _LOCKS_GUARD:
        guard = _PROBE_LOCKS.setdefault((channel, address), Lock())
    with guard:
        for _ in range(retries + 1):
            try:
                delay = probe(channel, url=address, timeout_ms=timeout_seconds * 1000,
                              expected='200/204', channel_only=channel_only)
            except (OSError, ValueError, HTTPException):
                continue
            if type(delay) is int and delay > 0:
                return {'success': True, 'time_ms': delay}
    return failure


def run_group(address, channels, subscriptions, *, timeout_seconds, retries, max_parallel, db, probe):
    """Resolve subscriptions at run time and report an outcome per unique connection."""
    selected = set(subscriptions)
    populated = set()
    names = dict.fromkeys(channels)
    for node in db['nodes']:
        subscription = node.get('subscription')
        if subscription in selected and not node.get('stale'):
            names[node['proxy']['name']] = None
            populated.add(subscription)

    def check(name):
        return run(address, name, timeout_seconds=timeout_seconds, retries=retries,
                   probe=probe, channel_only=False)

    results = {}
    if names:
        with ThreadPoolExecutor(max_workers=min(max_parallel, len(names))) as pool:
            results = dict(zip(names, pool.map(check, names)))
    times = [result['time_ms'] for result in results.values() if result['success']]
    return {'success': bool(times), 'time_ms': min(times, default=-1),
            'successful_count': len(times), 'failed_count': len(results) - len(times),
            'empty_subscriptions_count': len(selected - populated), 'results': results}
