function bindRuleEditor(root, onClose) {
    const get = id => root.querySelector("#" + id);
    const editor = get("service-editor");
    const form = get("rule-editor-form");
    const dialog = get("rule-geo-picker");
    const open = get("rule-geo-open");
    const choices = [...dialog.querySelectorAll('input[type="checkbox"]')];

    function bindAttachments(prefix, inputName) {
        const fields = get(prefix + "-fields");
        const summary = get(prefix + "-summary");
        const opener = get(prefix + "-open");
        const initial = new Map([...fields.children].map(input => [input.value, input.dataset.label]));
        let selected = new Map(initial);

        function render() {
            fields.replaceChildren();
            summary.replaceChildren();
            for (const [value, text] of selected) {
                const input = document.createElement("input");
                input.type = "hidden";
                input.name = inputName;
                input.value = value;
                fields.append(input);

                const chip = document.createElement("span");
                chip.className = "rule-geo-chip";
                const label = document.createElement("span");
                label.textContent = text;
                const remove = document.createElement("button");
                remove.type = "button";
                remove.className = "rule-geo-remove";
                remove.dataset.geoValue = value;
                remove.textContent = "×";
                remove.setAttribute("aria-label", summary.dataset.remove + " " + text);
                chip.append(label, remove);
                summary.append(chip);
            }
            if (!selected.size) summary.textContent = summary.dataset.empty;
        }

        summary.addEventListener("click", event => {
            const remove = event.target.closest("button[data-geo-value]");
            if (!remove || form.dataset.saving === "1") return;
            const index = [...selected.keys()].indexOf(remove.dataset.geoValue);
            selected.delete(remove.dataset.geoValue);
            render();
            const buttons = summary.querySelectorAll("button");
            (buttons[Math.min(index, buttons.length - 1)] || opener).focus();
        });
        render();
        return {
            current: () => selected,
            set(value) { selected = value; render(); },
            reset() { selected = new Map(initial); render(); },
        };
    }

    const files = bindAttachments("rule-geo", "geo_file");
    const categories = bindAttachments("rule-index", "geo_category_ref");
    bindRuleCategorySearch(categories, form, get);

    open.addEventListener("click", () => {
        if (form.dataset.saving === "1") return;
        for (const choice of choices) choice.checked = files.current().has(choice.value);
        dialog.showModal();
    });
    get("rule-geo-cancel").addEventListener("click", () => dialog.close());
    get("rule-geo-confirm").addEventListener("click", () => {
        files.set(new Map(choices.filter(choice => choice.checked)
            .map(choice => [choice.value, choice.dataset.label])));
        dialog.close();
    });

    get("rule-editor-open")?.addEventListener("click", () => editor.showModal());
    get("rule-editor-cancel").addEventListener("click", () => {
        if (form.dataset.saving !== "1") editor.close();
    });
    editor.addEventListener("cancel", event => {
        if (form.dataset.saving === "1") event.preventDefault();
    });
    editor.addEventListener("close", () => {
        if (onClose) {
            onClose(editor.returnValue === "saved");
            return;
        }
        if (editor.hasAttribute("data-editing")) {
            location.replace(editor.dataset.returnUrl);
            return;
        }
        form.reset();
        form.querySelector("[data-import-status]")?.remove();
        files.reset();
        categories.reset();
    });
    if (editor.hasAttribute("data-editing")) editor.showModal();
}

document.addEventListener("DOMContentLoaded", () => {
    if (document.getElementById("service-editor")) bindRuleEditor(document);
});

(() => {
    const host = document.getElementById("rule-editor-host");
    if (!host) return;
    let loading = false;
    let note;

    function showError(link, message) {
        note = document.createElement("span");
        note.setAttribute("role", "alert");
        note.textContent = " " + message;
        link.after(note);
    }

    async function refreshResults(results, includeSources = true) {
        const url = new URL(location.href);
        if (results.id === "domain-results") url.searchParams.set("load", "1");
        const response = await fetch(url, {cache: "no-store"});
        if (!response.ok) throw new Error();
        const page = new DOMParser().parseFromString(await response.text(), "text/html");
        const next = page.getElementById(results.id);
        if (!next) throw new Error();
        if (results.id !== "scenario-rule-results") {
            results.replaceChildren(...next.childNodes);
        }
        const fields = results.id === "scenario-rule-results" ? [results] : [];
        if (fields.length && includeSources) fields.push(document.getElementById("scenario-geodata-sources"));
        for (const field of fields) {
            const replacement = page.getElementById(field.id);
            if (!replacement) continue;
            const choices = new Map([...field.querySelectorAll("select")].map(select => [select.name, select.value]));
            field.replaceChildren(...replacement.childNodes);
            for (const select of field.querySelectorAll("select")) {
                const value = choices.get(select.name);
                if ([...select.options].some(option => option.value === value)) select.value = value;
            }
        }
        const draft = page.getElementById("route-draft-data");
        if (draft && window.routeDraftRefresh) window.routeDraftRefresh(JSON.parse(draft.textContent), false);
    }

    window.refreshScenarioRules = (results, includeSources) => refreshResults(results, includeSources);

    document.addEventListener("click", async event => {
        const link = event.target.closest("a[href$='#service-editor']");
        if (!link || event.defaultPrevented || event.button !== 0 ||
            event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
        const url = new URL(link.href);
        if (url.origin !== location.origin || url.pathname !== "/" ||
            url.searchParams.get("tab") !== "services" ||
            !(url.searchParams.get("service_id") || url.searchParams.get("owner_scenario"))) return;
        event.preventDefault();
        if (loading || host.firstElementChild) return;
        note?.remove();
        loading = true;
        link.setAttribute("aria-busy", "true");
        try {
            await window.configurationDraft?.flush();
            url.hash = "";
            url.searchParams.set("fragment", "rule-editor");
            const response = await fetch(url, {cache: "no-store"});
            const data = await response.json();
            if (!response.ok || !data.editor) throw new Error(data.message || "Не удалось открыть редактор правила.");
            host.innerHTML = data.editor;
            bindRuleEditor(host, async saved => {
                host.replaceChildren();
                link.focus({preventScroll: true});
                const results = link.closest("#domain-results, #route-results, #scenario-rule-results");
                if (!saved || !results) return;
                loading = true;
                try {
                    await refreshResults(results);
                } catch {
                    showError(link, "Правило сохранено в черновик. Не удалось обновить список.");
                } finally {
                    loading = false;
                }
            });
        } catch (error) {
            host.replaceChildren();
            showError(link, error.message || "Не удалось открыть редактор правила.");
        } finally {
            link.removeAttribute("aria-busy");
            loading = false;
        }
    }, true);
})();

document.addEventListener("click", async event => {
    const button = event.target.closest("button[data-scenario-source]");
    if (!button || button.disabled) return;
    const localize = value => window.uiText?.(value) || value;
    const row = button.closest("tr");
    const status = row.querySelector(".scenario-source-status");
    const sizeCell = row.querySelector("[data-geodata-size]");
    sizeCell.dataset.geodataSize ||= sizeCell.textContent;
    const form = button.form;
    const params = new URLSearchParams({
        token: button.closest("#scenario-geodata-sources").dataset.probeToken,
        scenario: form.elements.scenario.value,
        id: button.dataset.scenarioSource,
        route: row.querySelector("select")?.value || "",
        default_route: form.elements.download_route.value,
    });
    const original = button.textContent;
    button.disabled = true;
    button.textContent = localize("Проверяем") + "…";
    button.removeAttribute("data-probe-result");
    status.textContent = "";
    status.removeAttribute("title");
    try {
        const response = await fetch("/api/scenarios/geodata/check", {method:"POST", body:params});
        const result = await response.json();
        if (!response.ok || !result.ok) throw new Error(result.message || "Источник недоступен по выбранному маршруту.");
        const size = result.size === null ? localize("Размер неизвестен") :
            new Intl.NumberFormat(document.documentElement.lang, {maximumFractionDigits: 1}).format(result.size / 1024) + localize(" КиБ");
        sizeCell.textContent = size;
        status.textContent = localize("Доступен");
        button.dataset.probeResult = "ok";
    } catch (error) {
        sizeCell.textContent = sizeCell.dataset.geodataSize;
        status.textContent = localize("Недоступен");
        status.title = localize(error.message);
        button.dataset.probeResult = "error";
    } finally {
        button.textContent = original;
        button.disabled = false;
    }
});
