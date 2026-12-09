function bindRuleCategorySearch(attachments, editorForm, get) {
    const dialog = get("rule-index-picker");
    const search = get("rule-index-search");
    const query = get("rule-index-query");
    const queryStatus = get("rule-index-query-status");
    const status = get("rule-index-status");
    const output = get("rule-index-results");
    const searchButton = search.querySelector('button[type="submit"]');
    const confirm = get("rule-index-confirm");
    const confirmLabel = confirm.textContent;
    const scenario = editorForm.elements.owner_scenario?.value;
    let selected, request;

    function identity(source, name) {
        return JSON.stringify([source, name.toLowerCase()]);
    }

    function showSelection() {
        confirm.textContent = confirmLabel + " (" + selected.size + ")";
    }

    function makePreview(item) {
        const details = document.createElement("details");
        const heading = document.createElement("summary");
        const records = document.createElement("pre");
        const more = document.createElement("button");
        heading.textContent = "Записи";
        records.className = "geodata-category-preview";
        more.type = "button";
        more.textContent = "Показать ещё";
        more.hidden = true;
        details.append(heading, records, more);
        let next = 0, loaded = false;

        async function load() {
            if (more.disabled || next === null) return;
            more.disabled = true;
            if (!loaded) records.textContent = "Читаем категорию…";
            try {
                const args = new URLSearchParams({kind: item.kind, name: item.name, offset: next});
                if (scenario) args.set("scenario", scenario);
                if (item.local_source) args.set("source", item.source_id);
                const endpoint = item.local_source ? "/api/geodata/category?" : "/api/geodata/catalog/category?";
                const response = await fetch(endpoint + args, {cache: "no-store"});
                const data = await response.json();
                if (!response.ok) throw new Error(data.message);
                if (!loaded) records.textContent = "";
                records.textContent += data.records.length ? data.records.join("\n") + "\n" : "";
                if (!records.textContent) records.textContent = "Категория пуста.";
                loaded = true;
                next = data.next;
                more.hidden = next === null;
                more.textContent = "Показать ещё";
            } catch (error) {
                if (!loaded) records.textContent = error.message;
                more.textContent = "Повторить";
                more.hidden = false;
            } finally {
                more.disabled = false;
            }
        }

        details.addEventListener("toggle", () => {
            if (details.open && !loaded) load();
        });
        more.addEventListener("click", load);
        return details;
    }

    function renderResults(results) {
        output.replaceChildren();
        status.textContent = "Найдено категорий: " + results.length;
        for (const item of results) {
            const row = document.createElement("div");
            row.className = "rule-index-result";
            const label = document.createElement("label");
            label.className = "rule-geo-choice";
            const checkbox = document.createElement("input");
            const name = document.createElement("span");
            const detail = document.createElement("small");
            const kind = item.kind === "geoip" ? "GeoIP" : "GeoSite";
            const key = identity(item.source_id, item.name);
            checkbox.type = "checkbox";
            checkbox.checked = selected.has(key);
            name.textContent = item.name + " · " + kind;
            detail.textContent = [item.source, Number(item.count).toLocaleString(document.documentElement.lang),
                item.match || item.example].filter(Boolean).join(" · ");
            name.append(detail);
            label.append(checkbox, name);
            checkbox.addEventListener("change", () => {
                if (checkbox.checked) {
                    const value = JSON.stringify([item.source_id, item.name]);
                    const source = item.local_source ? item.source : kind;
                    selected.set(key, [value, item.name + " · " + source]);
                } else {
                    selected.delete(key);
                }
                showSelection();
            });
            row.append(label, makePreview(item));
            output.append(row);
        }
    }

    function clearQueryStatus() {
        queryStatus.hidden = true;
        query.removeAttribute("aria-invalid");
    }

    function open() {
        if (editorForm.dataset.saving === "1" || dialog.open) return;
        const value = query.value.trim();
        if (!value) {
            queryStatus.hidden = false;
            query.setAttribute("aria-invalid", "true");
            query.focus();
            return;
        }
        clearQueryStatus();
        selected = new Map([...attachments.current()].map(([value, label]) => {
            const [source, name] = JSON.parse(value);
            return [identity(source, name), [value, label]];
        }));
        search.elements.q.value = value;
        output.replaceChildren();
        status.textContent = "";
        showSelection();
        dialog.showModal();
        search.elements.q.focus();
        search.requestSubmit();
    }

    get("rule-index-open").addEventListener("click", open);
    query.addEventListener("input", clearQueryStatus);
    editorForm.addEventListener("reset", clearQueryStatus);
    query.addEventListener("keydown", event => {
        if (event.key === "Enter" && !event.isComposing) {
            event.preventDefault();
            open();
        }
    });
    get("rule-index-cancel").addEventListener("click", () => dialog.close());
    confirm.addEventListener("click", () => {
        attachments.set(new Map(selected.values()));
        dialog.close();
    });
    dialog.addEventListener("close", () => {
        if (dialog.open) return;
        request?.abort();
        searchButton.disabled = false;
    });
    search.addEventListener("submit", async event => {
        event.preventDefault();
        request?.abort();
        const current = request = new AbortController();
        const args = new URLSearchParams(new FormData(search));
        if (scenario) args.set("scenario", scenario);
        if (args.get("source") === "meta") args.delete("source");
        query.value = args.get("q");
        searchButton.disabled = true;
        output.replaceChildren();
        status.textContent = "Ищем в онлайн-каталоге GeoDAT…";
        try {
            const response = await fetch("/api/geodata/catalog/search?" + args, {
                cache: "no-store", signal: current.signal,
            });
            const data = await response.json();
            if (!response.ok) throw new Error(data.message);
            if (request !== current || current.signal.aborted) return;
            renderResults(data.results);
            const errors = data.error_details || data.errors.map(message => ({message}));
            for (const {source, message} of errors) {
                const note = document.createElement("p");
                note.className = "catalog-error";
                const label = window.uiText(message);
                note.textContent = source ? source + " — " + label : label;
                output.prepend(note);
            }
        } catch (error) {
            if (request === current && !current.signal.aborted) {
                status.textContent = error.message || "Не удалось завершить поиск.";
            }
        } finally {
            if (request === current) searchButton.disabled = false;
        }
    });
}
