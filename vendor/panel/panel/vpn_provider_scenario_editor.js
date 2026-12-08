document.addEventListener("DOMContentLoaded", () => {
    const form = document.getElementById("provider-scenario-form");
    const state = JSON.parse(document.getElementById("provider-scenario-data").textContent);
    const ruleBody = document.getElementById("provider-rule-rows");
    const dnsBody = document.getElementById("provider-dns-rows");
    const fallbackOrder = ruleBody.closest("table").tFoot.rows[0].cells[0];
    const addRule = form.querySelector("[data-provider-add-rule]");
    const addDns = form.querySelector("[data-provider-add-dns]");
    const status = form.querySelector("[data-provider-status]");
    const dialog = document.getElementById("provider-rule-dialog");
    const ruleForm = document.getElementById("provider-rule-form");
    const conditionRoot = ruleForm.querySelector("[data-provider-condition-editor]");
    const conditionError = ruleForm.querySelector("[data-provider-condition-error]");
    const conditionEditor = window.serviceConditionEditor;
    const targetLabels = new Map(state.targets.map(({id, label}) => [id, label]));
    const translate = window.uiText || (value => value);
    let ruleIndex = -1;
    let activeConditions = null;

    function element(tag, value = "", className = "") {
        const node = document.createElement(tag);
        node.textContent = value;
        node.className = className;
        return node;
    }

    function button(label, handler, className = "") {
        const node = element("button", label, className);
        node.type = "button";
        node.addEventListener("click", handler);
        return node;
    }

    function cell(row, child) {
        row.appendChild(element("td")).append(child);
    }

    function focusAction(body, index, selector, fallback) {
        const row = body.rows[index];
        const current = row?.querySelector(selector);
        (current && !current.disabled ? current : row?.querySelector("input, button:not([disabled])") || fallback).focus();
    }

    function position(list, index, body, redraw, fallback, className = "rule-order") {
        const group = element("div", "", className);
        group.append(element("span", String(index + 1)));
        for (const [direction, step, arrow, label] of [
            ["up", -1, "↑", "Переместить выше"],
            ["down", 1, "↓", "Переместить ниже"],
        ]) {
            const next = index + step;
            const move = button(arrow, () => {
                [list[index], list[next]] = [list[next], list[index]];
                redraw();
                focusAction(body, next, `[data-provider-move="${direction}"]`, fallback);
            });
            move.dataset.providerMove = direction;
            move.disabled = next < 0 || next >= list.length;
            move.setAttribute("aria-label", translate(label));
            group.append(move);
        }
        return group;
    }

    function stateButton(item, body, index, redraw, fallback) {
        const node = button(translate(item.enabled ? "Включено" : "Отключено"), () => {
            item.enabled = !item.enabled;
            redraw();
            focusAction(body, index, ".state-toggle", fallback);
        }, "state-toggle " + (item.enabled ? "state-on" : "state-off"));
        node.setAttribute("aria-pressed", String(item.enabled));
        return node;
    }

    function removeButton(list, index, body, redraw, fallback) {
        return button(translate("Удалить"), () => {
            list.splice(index, 1);
            redraw();
            focusAction(body, Math.min(index, list.length - 1), ".danger", fallback);
        }, "danger");
    }

    function emptyRow(body, message) {
        const td = body.insertRow().insertCell();
        td.colSpan = body.closest("table").tHead.rows[0].cells.length;
        td.textContent = translate(message);
        td.className = "hint";
    }

    function editRule(index) {
        ruleIndex = index;
        const rule = state.rules[index];
        document.getElementById("provider-rule-title").textContent = translate(rule ? "Редактировать правило" : "Создать правило");
        conditionRoot.replaceChildren();
        conditionError.hidden = true;
        activeConditions = null;
        if (!rule || rule.conditions) {
            activeConditions = conditionEditor.mount(conditionRoot, rule?.conditions ?? {
                kind: "DOMAIN", value: "", no_resolve: false,
            }, {portFilters: true, onChange: () => { conditionError.hidden = true; }});
        } else {
            conditionRoot.append(element("p", translate("Тип условия недоступен для редактирования."), "hint"),
                element("code", rule.match));
        }
        ruleForm.elements.target.value = rule?.target ?? form.elements.fallback.value;
        dialog.showModal();
        if (activeConditions) activeConditions.focus();
        else ruleForm.elements.target.focus();
    }

    function drawRules() {
        ruleBody.replaceChildren();
        fallbackOrder.textContent = state.rules.length + 1;
        if (!state.rules.length) emptyRow(ruleBody, "Правила не добавлены.");
        for (const [index, rule] of state.rules.entries()) {
            const row = ruleBody.insertRow();
            const edit = button("", () => editRule(index), "rule-name-link");
            edit.setAttribute("aria-haspopup", "dialog");
            edit.append(rule.conditions ? conditionEditor.summary(rule.conditions)
                : element("code", rule.match));
            cell(row, position(state.rules, index, ruleBody, drawRules, addRule));
            cell(row, edit);
            cell(row, document.createTextNode(rule.conditions ? String(conditionEditor.count(rule.conditions)) : "—"));
            cell(row, element("span", targetLabels.get(rule.target) ?? rule.target));
            cell(row, stateButton(rule, ruleBody, index, drawRules, addRule));
            cell(row, removeButton(state.rules, index, ruleBody, drawRules, addRule));
        }
    }

    function dnsInput(rule, key, label, placeholder = "") {
        const input = element("input");
        input.value = rule[key];
        input.placeholder = placeholder;
        input.spellcheck = false;
        input.required = key === "address";
        input.dataset.key = key === "match" ? "zones" : key;
        input.setAttribute("aria-label", translate(label));
        input.addEventListener("input", () => { rule[key] = input.value; });
        return input;
    }

    function drawDns() {
        dnsBody.replaceChildren();
        if (!state.dns.length) emptyRow(dnsBody, "DNS-серверы не добавлены.");
        for (const [index, rule] of state.dns.entries()) {
            const row = dnsBody.insertRow();
            const address = dnsInput(rule, "address", "Адрес", "https://1.1.1.1/dns-query");
            const route = element("span");
            const updateRoute = () => {
                const target = address.value.split("#", 2)[1] || "DIRECT";
                route.textContent = targetLabels.get(target) ?? target;
            };
            address.addEventListener("input", updateRoute);
            updateRoute();
            cell(row, position(state.dns, index, dnsBody, drawDns, addDns, "dns-order"));
            cell(row, document.createTextNode("—"));
            cell(row, address);
            cell(row, dnsInput(rule, "match", "Зоны DNS", translate("По умолчанию")));
            cell(row, route);
            cell(row, stateButton(rule, dnsBody, index, drawDns, addDns));
            cell(row, removeButton(state.dns, index, dnsBody, drawDns, addDns));
        }
    }

    addRule.addEventListener("click", () => editRule(-1));
    const closeRule = () => dialog.close();
    dialog.querySelector("[data-provider-rule-cancel]").addEventListener("click", closeRule);
    if (typeof bindDialogBackdrop === "function") bindDialogBackdrop(dialog, closeRule);
    ruleForm.addEventListener("submit", event => {
        event.preventDefault();
        const target = ruleForm.elements.target.value;
        const conditions = activeConditions?.tree ?? null;
        if (activeConditions && !conditionEditor.complete(conditions)) {
            conditionError.textContent = translate("Заполните все условия.");
            conditionError.hidden = false;
            return;
        }
        if (conditions?.kind === "PROTOCOL" && target !== "DIRECT") {
            conditionError.textContent = translate("В профиле подписки для BitTorrent выберите DIRECT.");
            conditionError.hidden = false;
            return;
        }
        if (ruleIndex === -1) {
            ruleIndex = state.rules.length;
            state.rules.push({conditions, target, enabled: true});
        } else {
            Object.assign(state.rules[ruleIndex], {conditions, target});
        }
        closeRule();
        drawRules();
        focusAction(ruleBody, ruleIndex, ".rule-name-link", addRule);
    });
    addDns.addEventListener("click", () => {
        state.dns.push({match: "", address: "", enabled: true});
        drawDns();
        dnsBody.lastElementChild.querySelector('input[required]').focus();
    });

    async function request(url, body) {
        const options = body ? {method: "POST", body} : {cache: "no-store"};
        const response = await fetch(url, {...options, signal: AbortSignal.timeout(10000)});
        const data = await response.json();
        if (!response.ok || data.ok === false) throw new Error(data.message || translate("Не удалось сохранить изменения"));
        return data;
    }

    async function save(payload) {
        if (form.dataset.saving === "1") return;
        form.dataset.saving = "1";
        const controls = [...form.querySelectorAll("button,input,select")].filter(node => !node.disabled);
        for (const control of controls) control.disabled = true;
        status.textContent = translate("Сохранение сценария…");
        try {
            const body = new URLSearchParams({
                action: "subscription_scenario_save",
                channel: form.dataset.providerChannel,
                payload: JSON.stringify({revision: state.revision, ...payload}),
            });
            const queued = await request(form.action, body);
            if (!Number.isSafeInteger(queued.job_id)) throw new Error(translate("Не удалось сохранить изменения"));
            const deadline = Date.now() + 180000;
            while (Date.now() < deadline) {
                await new Promise(resolve => setTimeout(resolve, 1200));
                let history;
                try {
                    history = await request("/api/actions/history?before=" + (queued.job_id + 1));
                } catch {
                    status.textContent = translate("Ожидаем связь с панелью…");
                    continue;
                }
                const job = history.jobs.find(row => row.id === queued.job_id);
                if (!job) throw new Error(translate("Задание не найдено."));
                if (job.message) status.textContent = translate(job.message);
                if (job.status === "done") {
                    if (window.parent === window) location.replace(form.querySelector("[data-scenario-dismiss]").href);
                    else window.parent.postMessage({type: "scenario-editor-saved", action: "subscription_scenario_save"}, location.origin);
                    return;
                }
                if (["failed", "cancelled"].includes(job.status)) {
                    throw new Error(job.message || translate("Не удалось сохранить изменения"));
                }
            }
            status.textContent = translate("Задание ещё выполняется. Проверьте очередь.");
        } catch (error) {
            status.textContent = translate(error.message);
        } finally {
            delete form.dataset.saving;
            for (const control of controls) control.disabled = false;
        }
    }

    form.addEventListener("submit", event => {
        event.preventDefault();
        save({
            name: form.elements.name.value,
            rules: state.rules,
            fallback: form.elements.fallback.value,
            dns: state.dns,
            ipv6: form.elements.ipv6.checked,
        });
    });
    form.querySelector("[data-provider-reset]").addEventListener("click", () => {
        if (window.confirm(translate("Вернуть правила и DNS провайдера?"))) save({reset: true});
    });
    drawRules();
    drawDns();
    const params = new URLSearchParams(location.search);
    const selectedRule = params.get("profile_rule");
    if (selectedRule !== null && /^\d+$/.test(selectedRule) && params.get("profile_revision") === state.revision) {
        const index = Number(selectedRule);
        if (index < state.rules.length) editRule(index);
    }
});
