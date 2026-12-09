(() => {
    function queueEvents() {
        if (window.panelEvents) return window.panelEvents;
        try {
            return window.parent.panelEvents;
        } catch {
            return null;
        }
    }

    window.waitForPanelJob = (id, {
        timeout = 180000,
        onUpdate,
        onUnavailable,
        failureMessage = "Действие не выполнено",
        missingMessage = "Задание не найдено.",
        timeoutMessage = "Задание ещё выполняется. Проверьте очередь.",
    } = {}) => {
        if (!Number.isSafeInteger(id) || id < 1) {
            return Promise.reject(new Error("Панель не вернула номер задания"));
        }
        return new Promise((resolve, reject) => {
            const events = queueEvents();
            let retryTimer;
            let polling;
            let finished = false;
            const deadline = setTimeout(() => {
                settle(reject, new DOMException(timeoutMessage, "TimeoutError"));
            }, timeout);

            function settle(complete, value) {
                finished = true;
                clearTimeout(retryTimer);
                clearTimeout(deadline);
                polling?.abort();
                events?.removeEventListener("queue", receive);
                events?.removeEventListener("disconnected", retrySoon);
                complete(value);
            }

            function notify(job) {
                onUpdate?.(job);
                if (job.status === "done") settle(resolve, job);
                else if (job.status === "failed" || job.status === "cancelled") {
                    const {message} = job;
                    settle(reject, new Error(window.uiText(message) || failureMessage));
                }
            }

            function receive(event) {
                const job = event.detail.jobs.find(item => item.id === id);
                if (job) notify(job);
            }

            function schedule(delay) {
                if (finished || polling) return;
                clearTimeout(retryTimer);
                retryTimer = setTimeout(poll, delay);
            }

            function retrySoon() {
                schedule(1200);
            }

            async function poll() {
                const request = polling = new AbortController();
                const requestDeadline = setTimeout(() => request.abort(), 6000);
                let jobs;
                try {
                    const response = await fetch("/api/actions/history?before=" + (id + 1), {
                        cache: "no-store",
                        signal: request.signal,
                    });
                    if (!response.ok) throw new Error();
                    const history = await response.json();
                    if (!Array.isArray(history?.jobs)) throw new Error();
                    jobs = history.jobs;
                } catch {
                    if (!finished) onUnavailable?.();
                } finally {
                    clearTimeout(requestDeadline);
                    polling = null;
                }
                if (finished) return;
                if (jobs) {
                    const job = jobs.find(item => item.id === id);
                    if (!job) {
                        settle(reject, new Error(missingMessage));
                        return;
                    }
                    notify(job);
                }
                // The event stream carries only the most recent jobs. Recheck older jobs by ID.
                schedule(events?.connected ? 10000 : 1200);
            }

            events?.addEventListener("queue", receive);
            events?.addEventListener("disconnected", retrySoon);
            retrySoon();
        });
    };
})();
