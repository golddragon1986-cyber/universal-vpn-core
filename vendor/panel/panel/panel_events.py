"""Coalesced panel updates for connected browsers."""
from concurrent.futures import Future, ThreadPoolExecutor
import json
import select
import socket
import threading
import time


class Changes:
    def __init__(self):
        self.condition = threading.Condition()
        self.revisions = {}

    def publish(self, topic):
        with self.condition:
            self.revisions[topic] = self.revisions.get(topic, 0) + 1
            self.condition.notify_all()

    def wait(self, seen, timeout):
        with self.condition:
            def updated():
                return {topic: self.revisions.get(topic, 0) for topic in seen
                        if self.revisions.get(topic, 0) != seen[topic]}
            return self.condition.wait_for(updated, timeout) or {}


CHANGES = Changes()
# Leave HTTP/1.1 connections available for commands when several windows are open.
STREAMS = threading.BoundedSemaphore(4)


def send_stream(handler, readers):
    if not STREAMS.acquire(blocking=False):
        handler.send_json({"message": "Event stream busy"}, 503)
        return
    try:
        handler.close_connection = True
        handler.connection.settimeout(8)
        handler.send_response(200)
        handler.send_header("Content-Type", "text/event-stream; charset=utf-8")
        handler.send_header("Cache-Control", "no-store, no-transform")
        handler.send_header("X-Accel-Buffering", "no")
        handler.send_header("Connection", "close")
        handler.end_headers()

        def send(topic, data):
            body = json.dumps(data, ensure_ascii=False, separators=(",", ":"))
            handler.wfile.write(f"event: {topic}\ndata: {body}\n\n".encode())
            handler.wfile.flush()

        seen = dict.fromkeys(readers, -1)
        initial = True
        heartbeat = time.monotonic() + 15
        while True:
            changed = CHANGES.wait(seen, min(2, max(0, heartbeat - time.monotonic())))
            # Wake promptly when a tab closes or changes its dashboard filters.
            if select.select([handler.connection], [], [], 0)[0] and not handler.connection.recv(1, socket.MSG_PEEK):
                return
            for topic, revision in changed.items():
                send(topic, readers[topic]())
                seen[topic] = revision
            if initial:
                send("ready", {})
                initial = False
            elif not changed and time.monotonic() >= heartbeat:
                send("heartbeat", {})
                heartbeat = time.monotonic() + 15
            if changed:
                heartbeat = time.monotonic() + 15
    except OSError:
        pass
    finally:
        STREAMS.release()


class VpnHealth:
    """Share periodic probes and join an in-flight manual check of the same node."""
    def __init__(self, active_nodes, check_delay, interval=120):
        self.active_nodes = active_nodes
        self.check_delay = check_delay
        self.interval = interval
        self.lock = threading.Lock()
        self.active = set()
        self.results = {}
        self.inflight = {}

    def snapshot(self):
        with self.lock:
            return self.results.copy()

    def measure(self, name):
        with self.lock:
            current = self.inflight.get(name)
            if current is None:
                pending = self.inflight[name] = Future()
        if current is not None:
            return current.result()
        try:
            delay = self.check_delay(name)
        except Exception:
            delay = -1
        with self.lock:
            active = name in self.active
            if active:
                self.results[name] = delay
            pending.set_result(delay)
            del self.inflight[name]
        if active:
            CHANGES.publish("vpn")
        return delay

    def refresh(self, pool):
        names = self.active_nodes()
        with self.lock:
            self.active = set(names)
            current = self.results
            self.results = {name: delay for name, delay in current.items() if name in self.active}
            removed = len(current) != len(self.results)
        if removed:
            CHANGES.publish("vpn")
        list(pool.map(self.measure, names))

    def start(self):
        def run():
            with ThreadPoolExecutor(max_workers=3, thread_name_prefix="vpn-check") as pool:
                while True:
                    started = time.monotonic()
                    self.refresh(pool)
                    time.sleep(max(1, started + self.interval - time.monotonic()))
        threading.Thread(target=run, daemon=True, name="vpn-health").start()
