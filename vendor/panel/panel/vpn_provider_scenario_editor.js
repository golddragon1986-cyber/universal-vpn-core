document.addEventListener("DOMContentLoaded", () => {
    const form = document.getElementById("provider-scenario-form");
    const state = JSON.parse(document.getElementById("provider-scenario-data").textContent);
    const ruleBody = document.getElementById("provider-rule-rows");
    const fallbackOrder = ruleBody.closest("table").tFoot.rows[0].cells[0];
    const addRule = form.querySelector("[data-provider-add-rule]");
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

    const dnsRoutes = {INHERIT: translate("По умолчанию"), ...Object.fromEntries(targetLabels),
        DIRECT: translate("Напрямую (DIRECT)")};
    const dns = window.dnsGroupEditor.mount(form.querySelector("[data-provider-dns-groups]"), {
        dialog: "provider-dns-group-dialog",
        groups: state.dns_groups,
        defaultRoute: "INHERIT",
        routes: dnsRoutes,
        ownScope: state.name,
        labelRoute(group) {
            if (group.addresses.length && group.addresses.every(address => address.startsWith("rcode://"))) return "REJECT";
            const inherited = group.route === "INHERIT";
            const target = inherited ? form.elements.fallback.value : group.route;
            const label = dnsRoutes[target] ?? target;
            const systemOnly = group.addresses.length && group.addresses.every(address => address === "system");
            const unsupported = systemOnly && !["DIRECT", "REJECT"].includes(target);
            const effective = unsupported ? (inherited ? "REJECT" : label + " · REJECT") : label;
            return inherited ? translate("По умолчанию") + " · " + effective : effective;
        },
    });
    form.elements.fallback.addEventListener("change", dns.draw);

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
            dns_groups: dns.groups,
            fake_ip: form.elements.fake_ip.checked,
            ipv6: form.elements.ipv6.checked,
        });
    });
    form.querySelector("[data-provider-reset]").addEventListener("click", () => {
        if (window.confirm(translate("Вернуть правила и DNS провайдера?"))) save({reset: true});
    });
    drawRules();
    const params = new URLSearchParams(location.search);
    if (params.get("profile_revision") === state.revision && dns.openGroup(params.get("dns_group"))) return;
    const selectedRule = params.get("profile_rule");
    if (selectedRule !== null && /^\d+$/.test(selectedRule) && params.get("profile_revision") === state.revision) {
        const index = Number(selectedRule);
        if (index < state.rules.length) editRule(index);
    }
});
