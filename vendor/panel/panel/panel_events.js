(() => {
    const events = new EventTarget();
    events.connected = false;
    window.panelEvents = events;
    if (!window.EventSource) return;

    let source, retry, watchdog;
    let url = "/api/panel-events?vpn_labels=1";
    let retryDelay = 5000;

    function connection(connected) {
        if (events.connected === connected) return;
        events.connected = connected;
        events.dispatchEvent(new Event(connected ? "connected" : "disconnected"));
    }

    function close() {
        clearTimeout(retry);
        clearTimeout(watchdog);
        source?.close();
        source = null;
        connection(false);
    }

    function reconnect() {
        close();
        if (!document.hidden) {
            retry = setTimeout(open, retryDelay);
            retryDelay = Math.min(30000, retryDelay * 2);
        }
    }

    function open() {
        if (source || document.hidden) return;
        const stream = source = new EventSource(url);
        const watch = () => {
            clearTimeout(watchdog);
            watchdog = setTimeout(reconnect, 35000);
        };
        watchdog = setTimeout(reconnect, 5000);
        for (const topic of ["ready", "heartbeat", "queue", "vpn", "dashboard"]) {
            stream.addEventListener(topic, message => {
                if (stream !== source) return;
                watch();
                if (topic === "ready") {
                    retryDelay = 5000;
                    connection(true);
                }
                else if (topic !== "heartbeat") {
                    events.dispatchEvent(new CustomEvent(topic, {detail: JSON.parse(message.data)}));
                }
            });
        }
        stream.onerror = () => { if (stream === source) reconnect(); };
    }

    events.setDashboard = query => {
        query.set("dashboard", "1");
        query.set("vpn_labels", "1");
        const next = "/api/panel-events?" + query;
        if (next === url) return;
        url = next;
        close();
        open();
    };
    document.addEventListener("DOMContentLoaded", open);
    document.addEventListener("visibilitychange", () => document.hidden ? close() : open());
    window.addEventListener("pagehide", close);
    window.addEventListener("pageshow", open);
})();
