window.dnsGroupEditor = (() => {
    const text = value => window.uiText?.(value) || value;

    function element(tag, value = "", className = "") {
        const node = document.createElement(tag);
        node.textContent = value;
        node.className = className;
        return node;
    }

    function button(label, action, className = "") {
        const node = element("button", text(label), className);
        node.type = "button";
        node.addEventListener("click", action);
        return node;
    }

    function appendCell(row, value) {
        const cell = row.insertCell();
        if (typeof value === "string") cell.textContent = value;
        else cell.append(value);
        return cell;
    }

    function listing(values, fallback = "—") {
        if (!values.length) return fallback;
        const list = element("ul", "", "dns-group-list");
        for (const value of values) list.append(element("li", value));
        return list;
    }

    const multiline = value => value.split(/\r?\n/).map(line => line.trim()).filter(Boolean);

    function mount(owner, options) {
        const body = owner.querySelector("[data-dns-group-rows]");
        const add = owner.querySelector("[data-dns-group-add]");
        const dialog = document.getElementById(options.dialog);
        const form = dialog.querySelector("form");
        const groups = options.groups.map(group => ({...group}));
        let sceneGroups = options.sceneGroups || [];
        const labelRoute = options.labelRoute || (group => group.display_route || options.routes[group.route] || group.route);
        const changed = options.onChange || (() => {});
        let editing = -1;
        let opener = null;

        function edit(index, trigger) {
            editing = index;
            opener = trigger;
            const group = groups[index];
            dialog.querySelector("h2").textContent = text(group ? "Редактировать DNS-группу" : "Создать DNS-группу");
            form.elements.name.setCustomValidity("");
            form.elements.addresses.setCustomValidity("");
            form.elements.name.value = group?.name || "";
            form.elements.mode.value = group?.mode || "serial";
            form.elements.addresses.value = group?.addresses.join("\n") || "";
            form.elements.zones.value = group?.zones.join("\n") || "";
            form.elements.fake_ip.value = group?.fake_ip == null ? "" : group.fake_ip ? "1" : "0";
            const selectedRoute = group?.route || options.defaultRoute;
            const routes = {...options.routes};
            routes[selectedRoute] ||= selectedRoute;
            form.elements.route.replaceChildren(...Object.entries(routes).map(([route, label]) => {
                const option = new Option(label, route);
                if (options.labelRoute) option.textContent = options.labelRoute({addresses: [], ...group, route});
                option.selected = route === selectedRoute;
                return option;
            }));
            dialog.showModal();
            form.elements.name.focus();
        }

        function scenarioLink(group, openGroup = false) {
            const link = element("a", openGroup ? group.name : group.scenario_name, openGroup ? "rule-name-link" : "");
            const url = new URL(group.scenario_href, location.href);
            if (openGroup) {
                url.searchParams.set("dns_group", group.id);
                if (group.scenario_revision) url.searchParams.set("profile_revision", group.scenario_revision);
            }
            link.href = url.href;
            link.dataset.scenarioEditor = "";
            link.setAttribute("aria-haspopup", "dialog");
            return link;
        }

        function setFocus(index, selector) {
            const row = body.rows[sceneGroups.length + index];
            const control = row?.querySelector(selector);
            (control && !control.disabled ? control : row?.querySelector("[data-dns-group-edit]") || add).focus();
        }

        function draw() {
            body.replaceChildren();
            const rows = [...sceneGroups, ...groups];
            if (!rows.length) {
                const cell = body.insertRow().insertCell();
                cell.colSpan = body.closest("table").tHead.rows[0].cells.length;
                cell.textContent = text("DNS-группы не добавлены.");
                return;
            }
            rows.forEach((group, position) => {
                const row = body.insertRow();
                const index = position - sceneGroups.length;
                const editable = index >= 0;
                const order = element("div", String(position + 1), "dns-order");
                if (editable) {
                    for (const [arrow, delta, label] of [["↑", -1, "DNS выше"], ["↓", 1, "DNS ниже"]]) {
                        const next = index + delta;
                        const move = button(arrow, () => {
                            [groups[index], groups[next]] = [groups[next], groups[index]];
                            draw();
                            changed();
                            setFocus(next, `[data-dns-group-move="${delta}"]`);
                        });
                        move.dataset.dnsGroupMove = delta;
                        move.disabled = next < 0 || next >= groups.length;
                        move.setAttribute("aria-label", text(label));
                        order.append(move);
                    }
                }
                appendCell(row, order);
                let name = group.name;
                if (editable) {
                    name = button(group.name, event => edit(index, event.currentTarget), "rule-name-link");
                    name.textContent = group.name;
                    name.dataset.dnsGroupEdit = "";
                    name.setAttribute("aria-haspopup", "dialog");
                } else if (group.scenario_href) name = scenarioLink(group, true);
                appendCell(row, name);
                appendCell(row, listing(group.addresses));
                appendCell(row, group.scenario_href ? scenarioLink(group) : group.scenario_name || options.ownScope || text("Общие"));
                appendCell(row, labelRoute(group));
                const fakeIp = group.fake_ip == null && group.scenario_href ? scenarioLink(group)
                    : text(group.fake_ip == null ? "Наследовать" : group.fake_ip ? "Включено" : "Отключено");
                appendCell(row, fakeIp);
                const state = group.enabled ? "Включено" : "Отключено";
                if (editable) {
                    const toggle = button(state, () => {
                        group.enabled = !group.enabled;
                        draw();
                        changed();
                        setFocus(index, ".dns-state");
                    }, "dns-state state-toggle " + (group.enabled ? "state-on" : "state-off"));
                    toggle.setAttribute("aria-pressed", String(group.enabled));
                    appendCell(row, toggle);
                    const remove = button("Удалить", () => {
                        groups.splice(index, 1);
                        draw();
                        changed();
                        setFocus(Math.min(index, groups.length - 1), ".danger");
                    }, "danger");
                    appendCell(row, remove);
                } else {
                    appendCell(row, text(state));
                    appendCell(row, "—");
                }
            });
        }

        add.addEventListener("click", () => edit(-1, add));
        dialog.querySelector("[data-dns-group-cancel]").addEventListener("click", () => dialog.close());
        dialog.addEventListener("close", () => (opener?.isConnected ? opener : add).focus());
        if (typeof bindDialogBackdrop === "function") bindDialogBackdrop(dialog, () => dialog.close());

        form.addEventListener("submit", event => {
            event.preventDefault();
            const fields = form.elements;
            const addresses = multiline(fields.addresses.value);
            const name = fields.name.value.trim();
            fields.addresses.setCustomValidity(addresses.length ? "" : text("Укажите хотя бы один адрес DNS."));
            fields.name.setCustomValidity(name ? "" : text("Укажите название DNS-группы."));
            if (!form.reportValidity()) return;
            const existing = groups[editing];
            const group = {
                id: existing?.id || "dns-" + Date.now().toString(36) + "-" + Math.random().toString(36).slice(2, 8),
                name,
                addresses,
                zones: multiline(fields.zones.value),
                mode: fields.mode.value,
                route: fields.route.value,
                fake_ip: fields.fake_ip.value === "" ? null : fields.fake_ip.value === "1",
                enabled: existing?.enabled ?? true,
            };
            const index = existing ? editing : groups.length;
            groups[index] = group;
            draw();
            changed();
            opener = body.rows[sceneGroups.length + index].querySelector("[data-dns-group-edit]");
            dialog.close();
            opener.focus();
        });
        for (const key of ["name", "addresses"]) {
            form.elements[key].addEventListener("input", event => event.target.setCustomValidity(""));
        }
        draw();
        function openGroup(id) {
            const index = groups.findIndex(group => group.id === id);
            if (index < 0) return false;
            const trigger = body.rows[sceneGroups.length + index].querySelector("[data-dns-group-edit]");
            edit(index, trigger);
            return true;
        }
        function setSceneGroups(next) {
            sceneGroups = next;
            draw();
        }
        return {groups, draw, openGroup, setSceneGroups};
    }

    return {mount};
})();
