"""One connection check for a task, with operator-configurable defaults."""

from dataclasses import asdict, dataclass
from html import escape
from http.client import HTTPException
import json
from pathlib import Path
from threading import Lock
from urllib.parse import urlsplit
from weakref import WeakValueDictionary

from durable_io import write


SETTINGS = Path('/etc/mihomo/rules/connection-template.json')
SAVED_MESSAGE = 'Параметры шаблона сохранены.'
# Mihomo parses the delay endpoint's timeout as signed 16-bit milliseconds.
MAX_TIMEOUT_SECONDS = 32
_PROBE_LOCKS = WeakValueDictionary()
_LOCKS_GUARD = Lock()


@dataclass(frozen=True)
class Options:
    timeout_seconds: int = 5
    retries: int = 4

    @classmethod
    def parse(cls, values):
        timeout = _unsigned_int(values.get('timeout_seconds'))
        retries = _unsigned_int(values.get('retries'))
        if timeout is None or not 1 <= timeout <= MAX_TIMEOUT_SECONDS:
            raise ValueError(f'Укажите таймаут попытки от 1 до {MAX_TIMEOUT_SECONDS} секунд.')
        if retries is None or retries < 0:
            raise ValueError('Количество повторов должно быть целым числом от нуля.')
        return cls(timeout, retries)


def _unsigned_int(value):
    if isinstance(value, str) and value.isascii() and value.isdecimal():
        return int(value)
    return value if type(value) is int else None


def read_options():
    try:
        values = json.loads(SETTINGS.read_bytes())
    except FileNotFoundError:
        return Options()
    if not isinstance(values, dict):
        raise ValueError('Некорректные параметры шаблона.')
    return Options.parse(values)


def save_options(values):
    options = Options.parse(values)
    write(SETTINGS, json.dumps(asdict(options)).encode() + b'\n')


def _is_http_address(address):
    if not isinstance(address, str) or any(char.isspace() or ord(char) < 32 or ord(char) == 127 for char in address):
        return False
    try:
        url = urlsplit(address)
        return (url.scheme in {'http', 'https'} and bool(url.hostname) and url.username is None
                and '#' not in address and (url.port is None or 1 <= url.port <= 65535))
    except ValueError:
        return False


def run(address, channel, *, probe):
    """Use task inputs once and return the first success or the final failure."""
    failure = {'success': False, 'time_ms': -1}
    if not _is_http_address(address) or not isinstance(channel, str) or not channel.strip():
        return failure
    try:
        options = read_options()
    except (OSError, ValueError):
        return failure

    # Mihomo records the last result for each channel and URL. Keep another
    # invocation from replacing that entry while its outcome is being read.
    with _LOCKS_GUARD:
        guard = _PROBE_LOCKS.setdefault((channel, address), Lock())
    with guard:
        for _ in range(options.retries + 1):
            try:
                delay = probe(channel, url=address, timeout_ms=options.timeout_seconds * 1000,
                              expected='200/204', channel_only=True)
            except (OSError, ValueError, HTTPException):
                continue
            if type(delay) is int and delay > 0:
                return {'success': True, 'time_ms': delay}
    return failure


def render(message='', *, error=False):
    from ui_i18n import asset, text

    try:
        options = read_options()
    except (OSError, ValueError):
        options = Options()
        message, error = 'Не удалось прочитать параметры шаблона.', True
    feedback = ''
    if message:
        role = 'alert' if error else 'status'
        feedback = f'<p class="hint" role="{role}">{escape(text(message))}</p>'
    return (asset(Path(__file__).with_suffix('.html'))
            .replace('{{timeout_seconds}}', str(options.timeout_seconds))
            .replace('{{max_timeout_seconds}}', str(MAX_TIMEOUT_SECONDS))
            .replace('{{retries}}', str(options.retries))
            .replace('<!-- CONNECTION_TEMPLATE_FEEDBACK -->', feedback))
