(() => {
    const form = document.getElementById("scenario-failover-form");
    const fields = form.querySelector("fieldset");
    const button = form.querySelector('button[type="submit"]');
    const status = form.querySelector("[data-failover-save-status]");

    async function request(url, body) {
        const options = body ? {method: "POST", body} : {cache: "no-store"};
        const response = await fetch(url, {...options, signal: AbortSignal.timeout(10000)});
        const data = await response.json();
        if (!response.ok || data.ok === false) throw new Error(data.message || "Не удалось сохранить изменения");
        return data;
    }

    form.addEventListener("submit", async event => {
        event.preventDefault();
        if (button.disabled) return;
        const data = new URLSearchParams(new FormData(form));
        if (data.get("primary_scenario") === data.get("reserve_scenario")) {
            status.textContent = "Выберите резервный сценарий, отличный от основного.";
            return;
        }
        data.set("enabled", form.elements.enabled.checked ? "1" : "0");
        button.disabled = fields.disabled = true;
        status.textContent = "Сохраняем задачу автопереключения…";
        try {
            const queued = await request(form.getAttribute("action"), data);
            if (!Number.isSafeInteger(queued.job_id)) throw new Error("Не удалось сохранить изменения");
            for (;;) {
                await new Promise(resolve => setTimeout(resolve, 1200));
                let history;
                try {
                    history = await request("/api/actions/history?before=" + (queued.job_id + 1));
                } catch {
                    status.textContent = "Ожидаем связь с панелью…";
                    continue;
                }
                const job = history.jobs.find(row => row.id === queued.job_id);
                if (!job) throw new Error("Задание не найдено.");
                if (job.message) status.textContent = job.message;
                if (job.status === "done") break;
                if (["failed", "cancelled"].includes(job.status)) {
                    throw new Error(job.message || "Не удалось сохранить изменения");
                }
            }
            if (window.parent === window) location.replace("/?tab=scenarios");
            else window.parent.postMessage({type: "scenario-editor-saved", action: "scenario_failover_save"}, location.origin);
        } catch (error) {
            status.textContent = error.message;
        } finally {
            button.disabled = fields.disabled = false;
        }
    });
})();
