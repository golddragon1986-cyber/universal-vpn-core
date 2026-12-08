window.serviceConditionEditor = (() => {
    const groups = new Map([
        ["AND", "Все условия"], ["OR", "Любое из условий"], ["NOT", "Условие не выполняется"],
    ]);
    const leaves = new Map([
        ["DOMAIN-SUFFIX", "Суффикс домена"], ["DOMAIN", "Точный домен"],
        ["DOMAIN-KEYWORD", "Часть домена"], ["DOMAIN-REGEX", "Шаблон домена"],
        ["GEOSITE", "Список GeoSite"], ["GEOIP", "Список GeoIP"], ["SRC-GEOIP", "GeoIP источника"],
        ["IP-CIDR", "IP или сеть назначения"], ["IP-CIDR6", "IPv6 или сеть назначения"],
        ["SRC-IP-CIDR", "IP или сеть источника"], ["NETWORK", "Транспорт"],
        ["DST-PORT", "Порт назначения"], ["SRC-PORT", "Порт источника"], ["PROTOCOL", "Протокол"],
    ]);
    const fixedValues = new Map([
        ["NETWORK", [["tcp", "TCP"], ["udp", "UDP"]]],
        ["PROTOCOL", [["bittorrent", "BitTorrent"]]],
    ]);
    const geoFiles = new Map([
        ["GEOSITE", "GeoSite.dat"],
        ["GEOIP", "GeoIP.dat"],
        ["SRC-GEOIP", "GeoIP.dat"],
    ]);
    const resolveKinds = new Set(["GEOIP", "IP-CIDR", "IP-CIDR6"]);
    const portKinds = new Set(["DST-PORT", "SRC-PORT"]);
    const qualifierKinds = new Set(["NETWORK", "DST-PORT"]);
    const maxDepth = 12;
    const label = value => window.uiText?.(value) || value;

    function element(tag, value = "", className = "") {
        const node = document.createElement(tag);
        node.textContent = value;
        node.className = className;
        return node;
    }

    function select(options, value, title, change) {
        const select = element("select");
        select.setAttribute("aria-label", label(title));
        for (const [id, name] of options) {
            const option = element("option", label(name));
            option.value = id;
            select.append(option);
        }
        select.value = value;
        select.addEventListener("change", () => change(select.value));
        return select;
    }

    function button(text, className, handler) {
        const node = element("button", text, className);
        node.type = "button";
        node.addEventListener("click", handler);
        return node;
    }

    function appendGeoFile(container, kind, showSource = false) {
        const name = geoFiles.get(kind);
        if (name) {
            const source = label("Источник GeoDAT");
            const file = element("small", showSource ? `${source} · ${name}` : `(${name})`, "service-condition-geo-file");
            file.title = source;
            container.append(file);
        }
    }

    function blankCondition() {
        return {kind: "DOMAIN-SUFFIX", value: "", no_resolve: false};
    }

    function canFilter(kind) {
        return leaves.has(kind) && !portKinds.has(kind) && !fixedValues.has(kind);
    }

    function filteredCondition(node) {
        if (canFilter(node.kind)) return node;
        if (node.kind !== "AND") return null;
        const addresses = node.children.filter(child => canFilter(child.kind));
        if (addresses.length !== 1) return null;
        const filters = node.children.filter(child => child !== addresses[0]);
        const valid = filters.every(child => qualifierKinds.has(child.kind) && !child.no_resolve
            && (child.kind !== "NETWORK" || ["tcp", "udp"].includes(child.value)));
        return valid && new Set(filters.map(child => child.kind)).size === filters.length ? addresses[0] : null;
    }

    function normalizePorts(value) {
        return value.replace(/\s*-\s*/g, "-").split(/[/,;\s]+/).filter(Boolean).join("/");
    }

    function validPorts(value) {
        return !value || value.split("/").every(part => {
            const bounds = /^([0-9]{1,5})(?:-([0-9]{1,5}))?$/.exec(part);
            return bounds && Number(bounds[1]) >= 1 && Number(bounds[1]) <= Number(bounds[2] ?? bounds[1])
                && Number(bounds[2] ?? bounds[1]) <= 65535;
        });
    }

    function complete(tree, depth = 0) {
        if (!tree || depth > maxDepth) return false;
        if (groups.has(tree.kind)) {
            const children = tree.children;
            return Array.isArray(children) && (tree.kind === "NOT" ? children.length === 1 : children.length >= 2)
                && children.every(child => complete(child, depth + 1));
        }
        if (tree.kind === "PROTOCOL") return depth === 0 && tree.value === "bittorrent" && !tree.no_resolve;
        return leaves.has(tree.kind) && typeof tree.value === "string" && Boolean(tree.value.trim());
    }

    function mount(root, initialTree, {onChange = () => {}, kinds = leaves.keys(), portFilters = false} = {}) {
        let tree = initialTree ? structuredClone(initialTree) : blankCondition();
        const allowed = new Set(kinds);
        const changed = () => onChange(tree);
        const focus = (container = root) => container.querySelector("select, input:not([type=checkbox])")?.focus();

        function removeButton(remove) {
            const control = button("×", "service-condition-remove", remove);
            const title = label("Удалить условие");
            control.setAttribute("aria-label", title);
            control.title = title;
            return control;
        }

        function render(branch, update, remove, depth) {
            const address = portFilters && depth < maxDepth ? filteredCondition(branch) : null;
            const node = address || branch;
            const group = groups.has(node.kind);
            const view = element("div", "", group ? "service-condition-group" : "service-condition-row");
            const replace = next => {
                update(next);
                const replacement = render(next, update, remove, depth);
                view.replaceWith(replacement);
                changed();
                focus(replacement);
            };
            if (group) {
                const header = element("div", "", "service-condition-group-header");
                const options = [...groups].filter(([kind]) => kind !== "NOT" || node.children.length === 1);
                header.append(select(options, node.kind, "Тип условия", kind => {
                    const children = [...node.children];
                    if (kind !== "NOT" && children.length < 2) children.push(blankCondition());
                    replace({kind, children});
                }));
                if (remove) header.append(removeButton(remove));
                const body = element("div", "", "service-condition-children");
                const drawChildren = indexToFocus => {
                    body.replaceChildren(...node.children.map((child, index) => {
                        const removeChild = node.kind === "NOT" ? null : () => {
                            node.children.splice(index, 1);
                            if (node.children.length === 1) {
                                replace(node.children[0]);
                                return;
                            }
                            drawChildren(Math.min(index, node.children.length - 1));
                            changed();
                        };
                        return render(child, next => { node.children[index] = next; }, removeChild, depth + 1);
                    }));
                    if (indexToFocus !== undefined) focus(body.children[indexToFocus]);
                };
                drawChildren();
                view.append(header, body);
                if (node.kind !== "NOT" && depth < maxDepth) {
                    view.append(button(label("Добавить условие"), "service-condition-add", () => {
                        node.children.push(blankCondition());
                        drawChildren(node.children.length - 1);
                        changed();
                    }));
                }
                return view;
            }
            const parts = branch === node ? [node] : [...branch.children];
            const withFilters = replacement => parts.length === 1 ? replacement : {
                kind: "AND",
                children: parts.map(part => part === node ? replacement : part),
            };
            const setFilter = (kind, value) => {
                const index = parts.findIndex(part => part.kind === kind);
                if (value) {
                    const filter = {kind, value, no_resolve: false};
                    if (index < 0) parts.push(filter);
                    else parts[index] = filter;
                } else if (index >= 0) {
                    parts.splice(index, 1);
                }
                update(withFilters(node));
                changed();
            };
            const options = [...leaves].filter(([kind]) => kind === node.kind || (allowed.has(kind) && (depth === 0 || kind !== "PROTOCOL")));
            if (!leaves.has(node.kind)) options.unshift([node.kind, node.kind]);
            if (node.kind !== "PROTOCOL" && depth < maxDepth) options.push(...groups);
            const kindControl = select(options, node.kind, "Тип условия", kind => {
                if (groups.has(kind)) {
                    const current = withFilters(node);
                    replace({kind, children: kind === "NOT" ? [current] : [current, blankCondition()]});
                } else {
                    const value = fixedValues.get(kind)?.[0][0] ?? node.value;
                    const next = {kind, value, no_resolve: resolveKinds.has(kind) && Boolean(node.no_resolve)};
                    replace(address && canFilter(kind) ? withFilters(next) : next);
                }
            });
            kindControl.classList.add("service-condition-kind");
            view.append(kindControl);
            const setValue = value => {
                node.value = portKinds.has(node.kind) ? normalizePorts(value) : value;
                changed();
            };
            const values = fixedValues.get(node.kind);
            const match = address ? element("div", "", "service-condition-match") : view;
            if (address) view.append(match);
            if (values?.some(([value]) => value === node.value)) {
                match.append(select(values, node.value, "Значение условия", setValue));
            } else {
                const input = element("input");
                input.value = node.value ?? "";
                input.spellcheck = false;
                input.autocomplete = "off";
                input.setAttribute("aria-label", label("Значение условия"));
                input.addEventListener("input", () => setValue(input.value));
                match.append(input);
            }
            if (address) {
                view.classList.add("service-condition-qualified");
                const protocol = element("label", "", "service-condition-qualifier");
                protocol.append(element("span", label("Протокол")),
                    select([["", "Любой"], ...fixedValues.get("NETWORK")],
                        parts.find(part => part.kind === "NETWORK")?.value ?? "",
                        "Протокол", value => setFilter("NETWORK", value)));
                const portField = element("label", "", "service-condition-qualifier service-condition-ports");
                const ports = element("input");
                ports.value = (parts.find(part => part.kind === "DST-PORT")?.value ?? "").replaceAll("/", ", ");
                ports.placeholder = label("Все порты");
                ports.autocomplete = "off";
                ports.setAttribute("aria-label", label("Порты назначения"));
                ports.addEventListener("input", () => {
                    const value = normalizePorts(ports.value);
                    ports.setCustomValidity(validPorts(value) ? "" : label("Укажите порты от 1 до 65535. Диапазон задаётся через дефис."));
                    setFilter("DST-PORT", value);
                });
                portField.append(element("span", label("Порты назначения")), ports);
                view.append(protocol, portField);
                if (remove) view.append(removeButton(remove));
            }
            const controls = element("div", "", "service-condition-controls");
            appendGeoFile(controls, node.kind, true);
            if (resolveKinds.has(node.kind) || node.no_resolve) {
                const resolve = element("label", "", "service-condition-resolve");
                const check = element("input");
                check.type = "checkbox";
                check.checked = Boolean(node.no_resolve);
                check.addEventListener("change", () => {
                    node.no_resolve = check.checked;
                    changed();
                });
                resolve.append(check, label("Без запроса DNS"));
                controls.append(resolve);
            }
            if (remove && !address) controls.append(removeButton(remove));
            if (controls.childElementCount) view.append(controls);
            return view;
        }

        root.classList.add("service-condition-editor");
        root.replaceChildren(render(tree, next => { tree = next; }, null, 0));
        return {get tree() { return tree; }, focus: () => focus()};
    }

    function summary(tree) {
        const node = element("span", "", "service-condition-summary");
        const isGroup = groups.has(tree.kind);
        node.append(element("span", label(groups.get(tree.kind) || leaves.get(tree.kind) || tree.kind), "service-condition-name"));
        if (isGroup) {
            node.classList.add("service-condition-summary-group");
            const items = [];
            const buckets = new Map();
            for (const child of tree.children) {
                const key = `${child.kind}:${Boolean(child.no_resolve)}`;
                if (tree.kind !== "OR" || groups.has(child.kind)) items.push(child);
                else if (buckets.has(key)) buckets.get(key).value += ", " + child.value;
                else {
                    const entry = {...child};
                    buckets.set(key, entry);
                    items.push(entry);
                }
            }
            for (const child of items) node.append(summary(child));
        } else {
            const choices = fixedValues.get(tree.kind);
            const displayValue = choices ? tree.value.split(", ").map(value =>
                choices.find(([id]) => id === value)?.[1] ?? value).join(", ") :
                portKinds.has(tree.kind) ? tree.value.replaceAll("/", ", ") : tree.value;
            const value = element("span", displayValue, "service-condition-value");
            if (tree.no_resolve) value.title = label("Без запроса DNS");
            node.append(" ", value);
            appendGeoFile(node, tree.kind);
        }
        return node;
    }

    function count(tree) {
        return groups.has(tree.kind) ? tree.children.reduce((sum, child) => sum + count(child), 0) : 1;
    }

    return {mount, summary, complete, count};
})();
