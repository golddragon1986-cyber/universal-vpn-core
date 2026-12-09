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
    const inheritDnsRoute = "INHERIT";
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
            const name = typeof rule.name === "string" ? rule.name.trim() : "";
            const edit = button(name || `${translate("Правило")} ${index + 1}`, () => editRule(index), "rule-name-link");
            edit.setAttribute("aria-haspopup", "dialog");
            cell(row, position(state.rules, index, ruleBody, drawRules, addRule));
            cell(row, edit);
            cell(row, document.createTextNode(rule.conditions ? String(conditionEditor.count(rule.conditions)) : "—"));
            cell(row, element("span", targetLabels.get(rule.target) ?? rule.target));
            cell(row, stateButton(rule, ruleBody, index, drawRules, addRule));
            cell(row, removeButton(state.rules, index, ruleBody, drawRules, addRule));
        }
    }

    function dnsInput(value, key, label, placeholder = "") {
        const input = element("input");
        input.value = value;
        input.placeholder = placeholder;
        input.spellcheck = false;
        input.required = key === "address";
        input.dataset.key = key;
        input.setAttribute("aria-label", translate(label));
        return input;
    }

    function splitDnsAddress(value) {
        const index = value.indexOf("#");
        return index === -1 ? [value, ""] : [value.slice(0, index), value.slice(index + 1)];
    }

    function dnsRouteLabels(route, address) {
        const system = splitDnsAddress(address.trim())[0] === "system";
        const label = target => targetLabels.get(target) ?? target;
        const fallback = form.elements.fallback.value;
        const inherited = system && fallback && fallback !== "DIRECT" ? "REJECT" : label(fallback);
        for (const option of route.options) {
            const target = option.value;
            if (target === inheritDnsRoute) {
                option.textContent = [translate("По умолчанию"), inherited].filter(Boolean).join(" · ");
            } else if (target) {
                const blocked = system && !["DIRECT", "REJECT"].includes(target);
                option.textContent = label(target) + (blocked ? " · REJECT" : "");
            }
        }
        route.title = route.selectedOptions[0]?.textContent || "";
    }

    function dnsAddressControls(rule) {
        const [server, target] = splitDnsAddress(rule.address || "");
        const address = dnsInput(server, "address", "Адрес", "https://1.1.1.1/dns-query");
        const route = element("select");
        route.dataset.providerDnsRoute = "";
        route.setAttribute("aria-label", translate("Маршрут"));
        route.append(new Option("", inheritDnsRoute));
        for (const [id, label] of targetLabels) route.append(new Option(label, id));
        const responseOnly = new Option("REJECT", "");
        responseOnly.hidden = responseOnly.disabled = true;
        route.append(responseOnly);

        function selectTarget(id) {
            if (![...route.options].some(option => option.value === id)) route.append(new Option(id, id));
            route.value = id;
        }

        function showRoute(value) {
            route.disabled = value.startsWith("rcode://");
            if (route.disabled) route.value = "";
            else if (!route.value) route.value = inheritDnsRoute;
            dnsRouteLabels(route, value);
        }

        function storeAddress() {
            const value = address.value.trim();
            const [base, suffix] = splitDnsAddress(value);
            showRoute(base);
            rule.address = route.disabled ? value : base ? `${base}#${suffix || route.value}` : "";
        }

        selectTarget(target || inheritDnsRoute);
        showRoute(server);
        address.addEventListener("input", storeAddress);
        address.addEventListener("change", () => {
            const [base, suffix] = splitDnsAddress(address.value.trim());
            if (!suffix || base.startsWith("rcode://")) return;
            selectTarget(suffix);
            address.value = base;
            storeAddress();
        });
        route.addEventListener("change", storeAddress);
        return {address, route};
    }

    function drawDns() {
        dnsBody.replaceChildren();
        if (!state.dns.length) emptyRow(dnsBody, "DNS-серверы не добавлены.");
        for (const [index, rule] of state.dns.entries()) {
            const row = dnsBody.insertRow();
            const {address, route} = dnsAddressControls(rule);
            const zones = dnsInput(rule.match, "zones", "Зоны DNS", translate("По умолчанию"));
            zones.addEventListener("input", () => { rule.match = zones.value; });
            cell(row, position(state.dns, index, dnsBody, drawDns, addDns, "dns-order"));
            cell(row, document.createTextNode("—"));
            cell(row, address);
            cell(row, zones);
            cell(row, route);
            cell(row, stateButton(rule, dnsBody, index, drawDns, addDns));
            cell(row, removeButton(state.dns, index, dnsBody, drawDns, addDns));
        }
    }

    form.elements.fallback.addEventListener("change", () => {
        for (const route of dnsBody.querySelectorAll("[data-provider-dns-route]")) {
            dnsRouteLabels(route, route.closest("tr").querySelector('[data-key="address"]').value);
        }
    });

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
        const response = await fetch(url, {method: "POST", body, signal: AbortSignal.timeout(10000)});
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
            await window.waitForPanelJob(queued.job_id, {
                failureMessage: translate("Не удалось сохранить изменения"),
                onUpdate: job => { if (job.message) status.textContent = translate(job.message); },
                onUnavailable: () => { status.textContent = translate("Ожидаем связь с панелью…"); },
            });
            if (window.parent === window) location.replace(form.querySelector("[data-scenario-dismiss]").href);
            else window.parent.postMessage({type: "scenario-editor-saved", action: "subscription_scenario_save"}, location.origin);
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
