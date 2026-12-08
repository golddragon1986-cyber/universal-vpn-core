function bindDialogBackdrop(dialog, dismiss) {
    if (dialog.hasAttribute("data-custom-backdrop")) return;
    dialog.dataset.customBackdrop = "";

    function outside(event) {
        const bounds = dialog.getBoundingClientRect();
        return event.target === dialog && (event.clientX < bounds.left || event.clientX >= bounds.right ||
            event.clientY < bounds.top || event.clientY >= bounds.bottom);
    }

    let pressedOutside = false;
    dialog.addEventListener("pointerdown", event => { pressedOutside = outside(event); });
    dialog.addEventListener("click", event => {
        if (pressedOutside && outside(event)) dismiss();
        pressedOutside = false;
    });
}

function bindRuleEditor(root, onClose) {
    const get = id => root.querySelector("#" + id);
    const editor = get("service-editor");
    const form = get("rule-editor-form");
    const target = get("rule-editor-target");
    const exportOption = get("rule-routeros-export");
    const dnsAnswer = get("service-dns-answer");
    const dnsAnswerHint = get("rule-dns-answer-hint");
    const dnsPortHint = get("rule-dns-port-hint");
    const dnsAdvancedHint = get("rule-dns-advanced-hint");
    const conditionMode = get("rule-condition-mode");
    const simpleFields = form.querySelector("[data-rule-simple-conditions]");
    const advancedFields = form.querySelector("[data-rule-advanced-conditions]");
    const conditionRoot = form.querySelector("[data-rule-condition-editor]");
    const conditionError = form.querySelector("[data-rule-condition-error]");
    const conditionInput = form.elements.conditions;
    const originalConditions = JSON.parse(conditionInput.value);
    let conditions;

    function mountConditions() {
        conditions = window.serviceConditionEditor.mount(conditionRoot, originalConditions, {
            onChange(tree) {
                conditionInput.value = JSON.stringify(tree);
                conditionError.textContent = "";
            },
        });
    }

    function syncConditionMode() {
        const advanced = conditionMode.value === "advanced";
        simpleFields.hidden = simpleFields.disabled = advanced;
        advancedFields.hidden = !advanced;
        conditionInput.value = advanced ? JSON.stringify(conditions.tree) : "null";
        conditionError.textContent = "";
        syncRoutingOptions();
    }

    const dialog = get("rule-geo-picker");
    const open = get("rule-geo-open");
    const choices = [...dialog.querySelectorAll('input[type="checkbox"]')];
    const portRows = form.querySelector("[data-rule-port-rows]");
    const portTemplate = form.querySelector("[data-rule-port-template]");
    const addPort = form.querySelector("[data-add-rule-port]");
    const initialPortRows = [...portRows.children].map(row => row.cloneNode(true));

    addPort.addEventListener("click", () => {
        if (form.dataset.saving === "1") return;
        const row = portTemplate.content.firstElementChild.cloneNode(true);
        portRows.append(row);
        row.querySelector("input").focus();
    });
    portRows.addEventListener("click", event => {
        const remove = event.target.closest("[data-remove-rule-port]");
        if (!remove || form.dataset.saving === "1") return;
        const row = remove.closest(".rule-port-row");
        const neighbor = row.nextElementSibling || row.previousElementSibling;
        row.remove();
        syncRoutingOptions();
        (neighbor?.querySelector("[data-remove-rule-port]") || addPort).focus();
    });

    function syncRoutingOptions() {
        const advanced = conditionMode.value === "advanced";
        const hasPorts = !advanced && [...portRows.querySelectorAll('input[name="destination_ports"]')].some(input => input.value.trim());
        exportOption.disabled = advanced || hasPorts || ["DIRECT", "PASS"].includes(target.value);
        if (!advanced && exportOption.disabled) exportOption.checked = false;
        dnsAnswer.disabled = advanced || hasPorts;
        dnsAnswerHint.hidden = advanced || hasPorts;
        dnsPortHint.hidden = !hasPorts;
        dnsAdvancedHint.hidden = !advanced;
        dnsAnswer.setAttribute("aria-describedby", (advanced ? dnsAdvancedHint : hasPorts ? dnsPortHint : dnsAnswerHint).id);
    }

    target.addEventListener("change", syncRoutingOptions);
    portRows.addEventListener("input", syncRoutingOptions);
    conditionMode.addEventListener("change", syncConditionMode);
    form.addEventListener("submit", event => {
        if (conditionMode.value !== "advanced" || window.serviceConditionEditor.complete(conditions.tree)) return;
        event.preventDefault();
        const error = "Заполните все условия.";
        conditionError.textContent = window.uiText?.(error) || error;
        conditions.focus();
    });
    mountConditions();
    syncConditionMode();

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

    function dismiss() {
        if (form.dataset.saving !== "1") editor.close("cancel");
    }

    bindDialogBackdrop(editor, dismiss);

    get("rule-editor-open")?.addEventListener("click", () => editor.showModal());
    get("rule-editor-cancel").addEventListener("click", dismiss);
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
        portRows.replaceChildren(...initialPortRows.map(row => row.cloneNode(true)));
        mountConditions();
        syncConditionMode();
        form.querySelector("[data-import-status]")?.remove();
        files.reset();
        categories.reset();
    });
    if (editor.hasAttribute("data-editing")) editor.showModal();
}

function disableLocalSourceChecks(root) {
    for (const button of root.querySelectorAll("button[data-scenario-source]")) {
        if (JSON.parse(button.dataset.sourceRecord).url) continue;
        button.disabled = true;
        button.title = window.uiText?.("Локальный файл") || "Локальный файл";
    }
}

function renderServiceConditionSummaries(root) {
    for (const host of root.querySelectorAll("[data-service-condition-summary]")) {
        host.replaceChildren(window.serviceConditionEditor.summary(JSON.parse(host.dataset.serviceConditionSummary)));
    }
}

document.addEventListener("DOMContentLoaded", () => {
    if (document.getElementById("service-editor")) bindRuleEditor(document);
    disableLocalSourceChecks(document);
    renderServiceConditionSummaries(document);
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
            if (field.id === "scenario-geodata-sources") disableLocalSourceChecks(field);
            for (const select of field.querySelectorAll("select")) {
                const value = choices.get(select.name);
                if ([...select.options].some(option => option.value === value)) select.value = value;
            }
        }
        renderServiceConditionSummaries(results);
        const draft = page.getElementById("route-draft-data");
        if (draft && window.routeDraftRefresh) window.routeDraftRefresh(JSON.parse(draft.textContent), false);
    }

    window.refreshScenarioRules = (results, includeSources) => refreshResults(results, includeSources);
    window.refreshRouteResults = () => refreshResults(document.getElementById("route-results"));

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
    const section = event.target.closest("#scenario-geodata-sources");
    if (!section) return;
    const add = event.target.closest("[data-add-scenario-source]");
    const edit = event.target.closest("[data-scenario-source-edit]");
    const close = event.target.closest("[data-close-scenario-dialog]");
    if (add || edit) {
        event.preventDefault();
        const dialog = section.querySelector(add ? "#scenario-geodata-add" : "#scenario-geodata-edit");
        dialog.dataset.returnUrl = location.href;
        if (add) {
            const form = dialog.querySelector("form");
            form.reset();
            form.elements.id.dispatchEvent(new Event("change", {bubbles:true}));
        } else {
            const source = edit.closest("tr").querySelector("button[data-scenario-source]");
            const record = JSON.parse(source.dataset.sourceRecord);
            const fields = dialog.querySelector("form").elements;
            fields.id.value = source.dataset.scenarioSource;
            fields.name.value = record.name;
            fields.url.value = record.url;
            fields.url.readOnly = !record.editableURL;
            fields.url.required = record.editableURL;
            dialog.querySelector("[data-scenario-source-url]").hidden = !record.url;
            fields.mirrors.value = (record.mirrors || []).join("\n");
            fields.mirrors.disabled = fields.mirrors_present.disabled = !record.editableURL;
            dialog.querySelector("[data-scenario-source-mirrors]").hidden = !record.editableURL;
            dialog.querySelector("[data-scenario-mirrors-shared]").hidden = !record.editableURL;
        }
        bindDialogBackdrop(dialog, () => dialog.close());
        dialog.showModal();
        return;
    }
    if (close) {
        close.closest("dialog").close();
        return;
    }
    const button = event.target.closest("button[data-scenario-source]");
    if (!button || button.disabled) return;
    const localize = value => window.uiText?.(value) || value;
    const row = button.closest("tr");
    const status = row.querySelector(".scenario-source-status");
    const sizeCell = row.querySelector("[data-geodata-size]");
    sizeCell.dataset.geodataSize ||= sizeCell.textContent;
    const params = new URLSearchParams({
        token: section.dataset.probeToken,
        scenario: section.dataset.scenario,
        id: button.dataset.scenarioSource,
        route: row.querySelector("select")?.value || "",
    });
    button.disabled = true;
    button.textContent = localize("Проверяем") + "…";
    button.removeAttribute("data-probe-result");
    button.removeAttribute("title");
    status.textContent = "";
    let tlsFailure = false;
    try {
        const response = await fetch("/api/scenarios/geodata/check", {method:"POST", body:params});
        const result = await response.json();
        if (!response.ok || !result.ok) {
            tlsFailure = result.error === "tls";
            throw new Error(result.message || "Источник недоступен по выбранному маршруту.");
        }
        const size = result.size === null ? localize("Размер неизвестен") :
            new Intl.NumberFormat(document.documentElement.lang, {maximumFractionDigits: 1}).format(result.size / 1024) + localize(" КиБ");
        sizeCell.textContent = size;
        button.textContent = localize("Доступен");
        status.textContent = button.textContent;
        button.dataset.probeResult = "ok";
    } catch (error) {
        sizeCell.textContent = sizeCell.dataset.geodataSize;
        button.textContent = localize(tlsFailure ? "Сбой TLS" : "Недоступен");
        button.title = localize(error.message);
        status.textContent = button.title;
        button.dataset.probeResult = "error";
    } finally {
        button.disabled = false;
    }
});

document.addEventListener("change", event => {
    if (!event.target.matches('#scenario-geodata-add select[name="id"]')) return;
    const group = event.target.form.querySelector("[data-scenario-new-source]");
    group.hidden = Boolean(event.target.value);
    for (const input of group.querySelectorAll("input")) {
        input.disabled = group.hidden;
        input.required = !group.hidden;
    }
    group.querySelector('textarea[name="mirrors"]').disabled = group.hidden;
});
