(() => {
    const editor = document.currentScript.previousElementSibling;
    const tabs = [...editor.querySelectorAll("[data-scenario-tab]")];
    const fields = editor.querySelector(".scenario-json-editor");
    const textarea = fields.elements.scenario_json;
    let projectedJson = textarea.value;
    function activate(tab, focus = false) {
        const showJson = tab.dataset.scenarioTab === "json";
        if (showJson && focus && textarea.value === projectedJson) {
            editor.dispatchEvent(new CustomEvent("scenario-json-show", {
                bubbles: true, detail: {textarea, form: fields}
            }));
            projectedJson = textarea.value;
        }
        for (const candidate of tabs) {
            const selected = candidate === tab;
            candidate.setAttribute("aria-selected", String(selected));
            candidate.tabIndex = selected ? 0 : -1;
            document.getElementById(candidate.getAttribute("aria-controls")).hidden = !selected;
        }
        if (focus) tab.focus();
        const url = new URL(location.href);
        if (showJson) url.searchParams.set("scenario_view", "json");
        else url.searchParams.delete("scenario_view");
        history.replaceState(history.state, "", url);
    }
    tabs.forEach((tab, index) => {
        tab.addEventListener("click", () => activate(tab, true));
        tab.addEventListener("keydown", event => {
            const keys = {ArrowLeft: 1 - index, ArrowRight: 1 - index, Home: 0, End: 1};
            if (!Object.hasOwn(keys, event.key)) return;
            event.preventDefault();
            activate(tabs[keys[event.key]], true);
        });
    });
    if (new URL(location.href).searchParams.get("scenario_view") === "json") activate(tabs[1]);

    const save = fields.querySelector("button[type=submit]");
    const status = fields.querySelector("[data-scenario-json-status]");
    if (!save) return;
    fields.addEventListener("submit", async event => {
        event.preventDefault();
        if (save.disabled) return;
        try {
            JSON.parse(textarea.value);
        } catch {
            status.textContent = window.uiText("Проверьте синтаксис JSON.");
            return;
        }
        const payload = new URLSearchParams(new FormData(fields));
        save.disabled = true;
        status.textContent = "";
        try {
            const response = await fetch(fields.action, {method: "POST", body: payload});
            const statusData = await response.json();
            if (!response.ok || !statusData.ok) {
                status.textContent = window.uiText(statusData.message || "Не удалось сохранить черновик.");
                return;
            }
            const action = payload.get("action");
            window.configurationDraft?.updateStatus(statusData);
            document.dispatchEvent(new CustomEvent("configuration-draft-changed", {
                detail: {action, status: statusData}
            }));
            status.textContent = window.uiText(statusData.message || "Сохранено в черновик.");
            if (action === "scenario_failover_json_save") {
                if (window.parent === window) location.replace("/?tab=scenarios");
            } else {
                const url = new URL(location.href);
                url.searchParams.set("scenario_view", "json");
                location.replace(url);
            }
        } catch {
            status.textContent = window.uiText("Не удалось сохранить черновик.");
        } finally {
            save.disabled = false;
        }
    });
})();
