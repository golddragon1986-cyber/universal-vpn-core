(() => {
    const form = document.getElementById("scenario-failover-form");
    const fields = form.querySelector("fieldset");
    const button = form.querySelector('button[type="submit"]');
    const status = form.querySelector("[data-failover-save-status]");

    async function request(url, body) {
        const response = await fetch(url, {method: "POST", body, signal: AbortSignal.timeout(10000)});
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
            await window.waitForPanelJob(queued.job_id, {
                failureMessage: "Не удалось сохранить изменения",
                onUpdate: job => { if (job.message) status.textContent = job.message; },
                onUnavailable: () => { status.textContent = "Ожидаем связь с панелью…"; },
            });
            if (window.parent === window) location.replace("/?tab=scenarios");
            else window.parent.postMessage({type: "scenario-editor-saved", action: "scenario_failover_save"}, location.origin);
        } catch (error) {
            status.textContent = error.message;
        } finally {
            button.disabled = fields.disabled = false;
        }
    });
})();
