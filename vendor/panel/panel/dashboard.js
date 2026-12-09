(() => {
    const root = document.getElementById("dashboard");
    const get = name => root.querySelector("#dashboard-" + name);
    const channel = get("channel"), comparison = get("comparison"), direction = get("direction"), period = get("period");
    const status = get("status");
    const defaults = [channel.options[0].textContent, comparison.options[0].textContent];
    const configuredChannels = [...channel.options].slice(1).map(option => option.value);
    const numbers = new Intl.NumberFormat(document.documentElement.lang, {maximumFractionDigits: 1});
    const timeLabel = new Intl.DateTimeFormat(document.documentElement.lang, {hour: "2-digit", minute: "2-digit"});
    const expiryLabel = new Intl.DateTimeFormat(document.documentElement.lang, {
        dateStyle: "medium", timeStyle: "short", timeZone: "Europe/Moscow",
    });
    const timeUnits = Object.fromEntries(["day", "hour", "minute"].map(unit => [unit,
        new Intl.NumberFormat(document.documentElement.lang, {style: "unit", unit, unitDisplay: "short"}),
    ]));
    const colors = ["#88aaff", "#69dbb0", "#ffae79", "#c5a6fd"];
    const lineStyles = [
        {border: "solid", dashes: ""},
        {border: "dashed", dashes: "5 4"},
        {border: "dotted", dashes: "2 4"},
    ];
    const svgNS = "http://www.w3.org/2000/svg";
    const subscriptionsPerPage = 2;
    let subscriptionPage = 0;
    let response, controller, timer;
    const mainRoute = root.querySelector("#main_proxy");
    const scenarioChoice = root.querySelector("#scenario-choice");
    let committedRoute = mainRoute?.value;
    let committedScenario = scenarioChoice?.value;

    function svg(tag, attributes = {}, value) {
        const element = document.createElementNS(svgNS, tag);
        for (const [name, setting] of Object.entries(attributes)) element.setAttribute(name, setting);
        if (value !== undefined) element.textContent = value;
        return element;
    }

    function plot(container, curves, ceiling, since, until, maxGap) {
        const width = container.clientWidth, height = container.clientHeight;
        if (width < 100) return;
        const left = 38, right = width - 8, top = 7, bottom = height - 23;
        const frame = svg("svg", {"aria-hidden": "true", viewBox: `0 0 ${width} ${height}`});
        for (let tick = 0; tick <= 4; tick++) {
            const y = bottom - (bottom - top) * tick / 4;
            frame.append(svg("line", {x1: left, x2: right, y1: y, y2: y}));
            if (tick !== 4 || width >= 180) {
                frame.append(svg("text", {x: left - 6, y: y + 4, "text-anchor": "end"}, numbers.format(ceiling * tick / 4)));
            }
        }
        const clock = stamp => timeLabel.format(new Date(stamp * 1000));
        frame.append(svg("text", {x: left, y: height - 4}, clock(since)), svg("text", {x: right, y: height - 4, "text-anchor": "end"}, clock(until)));
        for (const [index, curve] of curves.entries()) {
            let previous = null;
            const coordinates = [];
            for (const [stamp, value] of curve.points) {
                if (!Number.isFinite(value)) {
                    previous = null;
                    continue;
                }
                const x = left + (right - left) * (stamp - since) / (until - since);
                const y = bottom - (bottom - top) * value / ceiling;
                coordinates.push((previous !== null && stamp - previous <= maxGap ? "L" : "M") + x.toFixed(2) + " " + y.toFixed(2));
                if (curve.points.length === 1) frame.append(svg("circle", {cx: x, cy: y, r: 2.5, fill: curve.color}));
                previous = stamp;
            }
            frame.append(svg("path", {d: coordinates.join(" "), stroke: curve.color, "stroke-dasharray": lineStyles[index].dashes}));
        }
        container.replaceChildren(frame);
    }

    function legend(element, curves) {
        element.replaceChildren(...curves.map((curve, index) => {
            const label = document.createElement("span");
            const line = document.createElement("i");
            line.style.color = curve.color;
            line.style.borderTopStyle = lineStyles[index].border;
            label.append(line, curve.label);
            return label;
        }));
    }

    function availableChannels(names) {
        const channels = [...new Set([...configuredChannels, ...names])].sort();
        [channel, comparison].forEach((select, index) => {
            const selected = select.value;
            const next = ["", ...channels];
            if ([...select.options].map(option => option.value).join("\0") === next.join("\0")) return;
            select.replaceChildren(new Option(defaults[index], ""), ...channels.map(name => new Option(name, name)));
            select.value = next.includes(selected) ? selected : "";
        });
    }

    function formatBytes(value) {
        if (!Number.isFinite(value)) return "—";
        const units = ["Б", "КиБ", "МиБ", "ГиБ", "ТиБ", "ПиБ"];
        let unit = 0;
        while (value >= 1024 && unit < units.length - 1) {
            value /= 1024;
            unit++;
        }
        return numbers.format(value) + " " + units[unit];
    }

    function subscriptionExpiry(expires, now) {
        if (expires === 0) return ["∞", "Без срока действия"];
        const date = new Date(expires * 1000);
        if (!Number.isFinite(expires) || !Number.isFinite(date.getTime())) return ["—", ""];
        const title = expiryLabel.format(date);
        if (expires <= now) return ["Срок истёк", title];
        const hours = Math.floor((expires - now) / 3600);
        const days = Math.floor(hours / 24);
        if (days) return [timeUnits.day.format(days) + " " + timeUnits.hour.format(hours % 24), title];
        if (hours) return [timeUnits.hour.format(hours), title];
        return [timeUnits.minute.format(Math.ceil((expires - now) / 60)), title];
    }

    function renderSubscriptions(subscriptions, now) {
        const list = get("subscription-list"), status = get("subscription-status");
        const pageCount = Math.ceil((subscriptions?.length ?? 0) / subscriptionsPerPage);
        subscriptionPage = Math.max(0, Math.min(subscriptionPage, pageCount - 1));
        get("subscription-pages").hidden = pageCount <= 1;
        get("subscription-previous").disabled = subscriptionPage === 0;
        get("subscription-next").disabled = subscriptionPage + 1 >= pageCount;
        if (!subscriptions?.length) {
            list.hidden = true;
            list.replaceChildren();
            status.hidden = false;
            status.textContent = subscriptions ? "Нет подписок" : "Нет данных";
            return;
        }
        const start = subscriptionPage * subscriptionsPerPage;
        const items = subscriptions.map((subscription, index) => {
            const item = document.createElement("li");
            // Cards on other pages still size their grid rows at the current width.
            item.style.gridArea = (index % subscriptionsPerPage + 1) + " / 1";
            item.classList.toggle("subscription-off-page", index < start || index >= start + subscriptionsPerPage);
            const name = document.createElement("strong");
            name.title = name.textContent = subscription.name;
            const values = document.createElement("dl");
            const [expiry, expiryDate] = subscriptionExpiry(subscription.expires, now);
            const used = formatBytes(subscription.used);
            const remaining = subscription.unlimited ? "∞" : formatBytes(subscription.remaining);
            for (const [label, value, title] of [
                ["Трафик", used + " / " + remaining, "Потрачено / осталось"],
                ["До окончания", expiry, expiryDate],
            ]) {
                const term = document.createElement("dt"), detail = document.createElement("dd");
                term.textContent = label;
                detail.textContent = value;
                if (title) detail.title = title;
                values.append(term, detail);
            }
            item.append(name, values);
            return item;
        });
        list.replaceChildren(...items);
        list.hidden = false;
        status.hidden = true;
    }

    function render() {
        if (!response) return;
        const old = response.now - response.minutes * 60;
        const flow = Number(direction.value);
        const curves = response.series.map((name, index) => {
            const points = response.traffic.map(([stamp, rates]) => [stamp, rates[index][flow]]);
            const value = points.at(-1)?.[1];
            return {points, color: colors[index], label: (name || defaults[0]) + " · " + (value == null ? "—" : numbers.format(value) + " Мбит/с")};
        });
        const maximum = Math.max(0, ...curves.flatMap(curve => curve.points.map(point => point[1])));
        legend(get("traffic-legend"), curves);
        plot(get("traffic"), curves, Math.max(20, Math.ceil(maximum / 20) * 20), old, response.now, 75);
        get("estimate").hidden = !response.series.some(Boolean);
        const [, cpu, systemUsed, systemTotal, containerUsed, containerLimit] = response.resources.at(-1) || [];
        const mib = value => numbers.format(value / (1024 ** 2)) + " МиБ";
        const memoryLabel = (used, total) => used == null ? "—" : mib(used) + (total ? " / " + mib(total) : "");
        const memoryShare = (used, total) => used == null || !total ? null : used * 100 / total;
        const resources = [
            {color: colors[2], label: "CPU · " + (cpu == null ? "—" : numbers.format(cpu) + "%"),
             points: response.resources.map(([stamp, cpu]) => [stamp, cpu])},
            {color: colors[3], label: "ОЗУ системы · " + memoryLabel(systemUsed, systemTotal),
             points: response.resources.map(([stamp, , used, total]) => [stamp, memoryShare(used, total)])},
            {color: colors[1], label: "ОЗУ контейнера · " + memoryLabel(containerUsed, containerLimit),
             points: response.resources.map(([stamp, , , total, used, limit]) => [stamp, memoryShare(used, limit || total)])},
        ];
        legend(get("resource-legend"), resources);
        plot(get("resources"), resources, 100, old, response.now, 45);
        get("connections").textContent = response.connections ? numbers.format(response.connections[0]) : "—";
        get("connections-detail").textContent = response.connections
            ? "TCP " + numbers.format(response.connections[1]) + " · UDP " + numbers.format(response.connections[2]) : "";
    }

    function filters() {
        const query = new URLSearchParams({minutes: period.value});
        query.append("channel", channel.value);
        if (comparison.value && comparison.value !== channel.value) query.append("channel", comparison.value);
        return query;
    }

    function systemLink(name, value, url) {
        const link = get(name).firstElementChild;
        link.textContent = value || "—";
        if (value && url) link.href = url;
        else link.removeAttribute("href");
    }

    function renderSystem(system = {}) {
        const webfig = new URL("/webfig/", location.origin);
        webfig.port = "";
        const firmwareVersion = system.firmware?.split(/\s/)[0];
        const changelog = firmwareVersion
            ? "https://mikrotik.com/download/changelogs?channelFilter=&versionFilter=" + encodeURIComponent(firmwareVersion)
            : null;
        systemLink("model", system.model, webfig);
        get("architecture").textContent = system.architecture || "—";
        systemLink("firmware", system.firmware, changelog);
        systemLink("core", system.core, system.core_url);
        systemLink("panel-version", system.panel, system.panel_url);
        get("storage").textContent = formatBytes(system.container_size) + " / " + formatBytes(system.storage_free);
    }

    function syncScenarioChoice(state, routeChanged = false) {
        if (!scenarioChoice || !mainRoute) return;
        if (state && (scenarioChoice.form?.inert || scenarioChoice.contains(document.activeElement))) return;
        const options = Array.from(scenarioChoice.options);
        const route = mainRoute.value;
        const available = option => !option.dataset.profileRoute || option.dataset.profileRoute === route;
        const selected = scenarioChoice.selectedOptions[0];
        const incoming = options.find(option => option.value === state?.selected && available(option));
        const normal = options.find(option => !option.dataset.profileRoute &&
            option.value === (state?.normal ?? state?.selected))?.value;
        if (normal) scenarioChoice.dataset.normalScenario = normal;
        if (incoming) committedScenario = incoming.value;

        const fallback = options.find(option => option.value === scenarioChoice.dataset.normalScenario);
        const saved = options.find(option => option.value === committedScenario && available(option)) || fallback;
        const provisional = route === committedRoute ? saved
            : options.find(option => option.dataset.profileRoute === route) || fallback;
        let effective = selected;
        if (routeChanged) effective = provisional;
        else if (incoming && !scenarioChoice.hasAttribute("data-scenario-submit-pending")) effective = incoming;
        if (!effective || !available(effective)) effective = provisional;
        for (const option of options) {
            if (option.dataset.profileRoute) option.hidden = option.disabled = !available(option);
            if (provisional) option.defaultSelected = option === provisional;
            if (state?.active) option.classList.toggle("current-route", option.value === state.active);
        }
        if (effective) {
            scenarioChoice.value = effective.value;
            scenarioChoice.title = effective.label;
        }
    }

    function renderRouting(routing) {
        if (!routing || document.documentElement.hasAttribute("data-panel-preview")) return;
        const state = routing.route;
        if (state && mainRoute && !mainRoute.form?.inert) {
            const options = Array.from(mainRoute.options);
            if (state.active) {
                if (window.activeRouteStates) window.activeRouteStates.mainRoute = state.active;
                for (const option of options) option.classList.toggle("current-route", option.value === state.active);
            }
            const selected = options.find(option => option.value === state.selected);
            // A different local value can be awaiting submission or a draft acknowledgment.
            const canFollow = mainRoute.value === state.selected
                || (mainRoute.value === committedRoute && !mainRoute.contains(document.activeElement));
            if (selected && state.selected !== committedRoute && canFollow) {
                for (const option of options) option.defaultSelected = option === selected;
                mainRoute.value = state.selected;
                mainRoute.title = selected.label;
                committedRoute = state.selected;
            }
            if (state.active) mainRoute.classList.toggle("chosen-route", mainRoute.value === state.active);
        }
        // A dashboard snapshot can arrive before the selected route is staged.
        if (state?.selected === mainRoute?.value) syncScenarioChoice(routing.scenario);
    }

    function show(data) {
        response = data;
        renderRouting(data.routing);
        availableChannels(data.channels);
        renderSubscriptions(data.subscriptions, data.now);
        renderSystem(data.system);
        render();
        status.textContent = !data.connections && data.traffic.length ? "Нет свежих данных от Mihomo."
            : data.traffic.length ? "" : "Накапливаем данные трафика…";
    }

    async function update() {
        clearTimeout(timer);
        if (document.hidden || window.panelEvents?.connected) return;
        controller?.abort();
        const request = new AbortController();
        controller = request;
        const query = filters();
        try {
            const result = await fetch("/api/dashboard?" + query, {cache: "no-store", signal: request.signal});
            if (!result.ok) throw new Error();
            const data = await result.json();
            if (controller !== request) return;
            show({...data, minutes: Number(query.get("minutes"))});
        } catch (error) {
            if (!request.signal.aborted) {
                status.textContent = "Не удалось загрузить данные.";
                if (!response) renderSubscriptions(null, 0);
            }
        } finally {
            if (controller === request && !window.panelEvents?.connected) timer = setTimeout(update, 15000);
        }
    }

    function openDashboard() {
        if (window.panelEvents?.setDashboard) {
            const connected = window.panelEvents.connected;
            window.panelEvents.setDashboard(filters());
            if (!response) {
                clearTimeout(timer);
                timer = setTimeout(update, 2000);
            }
            else if (!connected) update();
        } else {
            update();
        }
    }

    window.panelEvents?.addEventListener("dashboard", ({detail: data}) => {
        clearTimeout(timer);
        controller?.abort();
        controller = null;
        const next = {...data};
        if (!data.full && response) {
            const since = data.now - data.minutes * 60;
            for (const series of ["traffic", "resources"]) {
                next[series] = [...response[series], ...data[series]].filter(([stamp]) => stamp >= since);
            }
        }
        show(next);
    });
    window.panelEvents?.addEventListener("disconnected", update);
    mainRoute?.addEventListener("change", () => syncScenarioChoice(null, true));
    document.addEventListener("configuration-preview-applied", () => {
        committedRoute = mainRoute?.value;
        committedScenario = scenarioChoice?.value;
        syncScenarioChoice();
    });
    root.querySelector(".dashboard-routing")?.addEventListener("focusout", () => {
        queueMicrotask(() => renderRouting(response?.routing));
    });
    [period, channel, comparison].forEach(control => control.addEventListener("change", openDashboard));
    for (const [control, step] of [["subscription-previous", -1], ["subscription-next", 1]]) {
        get(control).addEventListener("click", () => {
            subscriptionPage += step;
            renderSubscriptions(response?.subscriptions, response?.now);
        });
    }
    direction.addEventListener("change", render);
    const chartSizeObserver = new ResizeObserver(render);
    chartSizeObserver.observe(get("traffic"));
    chartSizeObserver.observe(get("resources"));
    document.addEventListener("visibilitychange", () => {
        if (document.hidden) { clearTimeout(timer); controller?.abort(); }
        else update();
    });
    window.addEventListener("pagehide", () => { clearTimeout(timer); controller?.abort(); });
    openDashboard();
})();
