"""A reusable HTTP connection check and its runner for the Templates page."""

from dataclasses import asdict, dataclass
from http.client import HTTPException
from html import escape
import json
from pathlib import Path
from threading import TIMEOUT_MAX, Event, Lock, Thread
from urllib.parse import urlsplit


@dataclass(frozen=True)
class Parameters:
    address: str
    channel: str
    interval: int = 60
    retries: int = 4

    @classmethod
    def parse(cls, values, channels):
        address = values.get("address", "")
        if not isinstance(address, str):
            raise ValueError("Укажите HTTP- или HTTPS-адрес для проверки.")
        address = address.strip()
        try:
            url = urlsplit(address)
            if (url.scheme not in {"http", "https"} or not url.hostname
                    or url.username is not None or url.fragment
                    or any(char.isspace() or ord(char) < 32 or ord(char) == 127 for char in address)
                    or (url.port is not None and not 1 <= url.port <= 65535)):
                raise ValueError
        except ValueError:
            raise ValueError("Укажите HTTP- или HTTPS-адрес для проверки.") from None

        channel = values.get("channel")
        if not isinstance(channel, str) or channel not in channels:
            raise ValueError("Выберите доступный канал VPN.")
        interval = values.get("interval")
        retries = values.get("retries")
        if type(interval) is not int or not 1 <= interval < TIMEOUT_MAX:
            raise ValueError("Интервал должен быть положительным целым числом секунд.")
        if type(retries) is not int or retries < 0:
            raise ValueError("Количество повторов должно быть целым числом от нуля.")
        return cls(address, channel, interval, retries)


def run_cycle(parameters, probe, stopped):
    """Return the first positive delay, or -1 after the initial attempt and all retries."""
    for _ in range(parameters.retries + 1):
        if stopped():
            return None
        try:
            delay = probe(parameters.channel, url=parameters.address, expected="200/204", channel_only=True)
        except (OSError, ValueError, HTTPException):
            continue
        if type(delay) is int and delay > 0:
            return delay
    return -1


class ConnectionCheck:
    def __init__(self):
        self.lock = Lock()
        self.parameters = None
        self.result = None
        self.cancel = None

    def snapshot(self):
        with self.lock:
            return {
                "running": self.cancel is not None,
                "stopping": self.cancel is not None and self.cancel.is_set(),
                "parameters": asdict(self.parameters) if self.parameters else None,
                "result": self.result,
            }

    def start(self, parameters, probe):
        with self.lock:
            if self.cancel is not None:
                raise RuntimeError("Проверка уже запущена.")
            cancel = Event()
            worker = Thread(target=self._run, args=(parameters, probe, cancel),
                            name="connection-template", daemon=True)
            worker.start()
            self.cancel = cancel
            self.parameters = parameters
            self.result = None
        return self.snapshot()

    def stop(self):
        with self.lock:
            if self.cancel is not None:
                self.cancel.set()
        return self.snapshot()

    def _run(self, parameters, probe, cancel):
        try:
            while not cancel.is_set():
                result = run_cycle(parameters, probe, cancel.is_set)
                with self.lock:
                    if cancel.is_set():
                        break
                    self.result = result
                if cancel.wait(parameters.interval):
                    break
        finally:
            with self.lock:
                self.cancel = None


CHECK = ConnectionCheck()


def render(channels, default_address):
    from ui_i18n import asset

    state = CHECK.snapshot()
    defaults = asdict(Parameters(default_address, ""))
    options = "".join(f'<option value="{escape(name, quote=True)}">{escape(name)}</option>'
                      for name in sorted(set(channels), key=str.casefold))
    data = json.dumps({"state": state, "defaults": defaults}).replace("<", "\\u003c")
    return (asset(Path(__file__).with_suffix('.html'))
            .replace("<!-- CONNECTION_TEMPLATE_CHANNELS -->", options)
            .replace("<!-- CONNECTION_TEMPLATE_STATE -->", data))
