"""One connection check using variables and constants supplied by a task."""

from http.client import HTTPException
from threading import Lock
from urllib.parse import urlsplit
from weakref import WeakValueDictionary

# Mihomo parses the delay endpoint's timeout as signed 16-bit milliseconds.
MAX_TIMEOUT_SECONDS = 32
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


def run(address, channel, *, timeout_seconds, retries, probe):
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
                              expected='200/204', channel_only=True)
            except (OSError, ValueError, HTTPException):
                continue
            if type(delay) is int and delay > 0:
                return {'success': True, 'time_ms': delay}
    return failure
