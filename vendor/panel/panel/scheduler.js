(() => {
    const data = JSON.parse(document.getElementById('scheduler-data').textContent);
    const translate = text => window.uiText ? window.uiText(text) : text;
    const editor = document.getElementById('scheduler-editor');
    const dialog = document.getElementById('scheduler-dialog');
    const editorTitle = document.getElementById('scheduler-editor-title');
    const editorAlert = document.getElementById('scheduler-editor-error');
    const settings = document.getElementById('scheduler-editor-settings');
    const taskInfo = document.getElementById('scheduler-task-info');
    const addTask = document.getElementById('scheduler-add');
    const addStep = document.getElementById('scheduler-add-step');
    const saveTask = document.getElementById('scheduler-save');
    const closeTask = document.getElementById('scheduler-cancel');
    const help = document.getElementById('scheduler-help');
    const profileStatus = document.getElementById('scheduler-profile-status');
    const resetProfile = document.getElementById('scheduler-profile-reset');
    const editProfile = document.getElementById('scheduler-profile-edit');
    const runProfile = document.getElementById('scheduler-profile-run');
    const taskRows = new Map();
    const list = document.getElementById('scheduler-list');
    const steps = document.getElementById('scheduler-steps');
    const alert = document.getElementById('scheduler-error');
    const endpoint = '/api/scheduler';
    const balanceLabels = new Map(data.balance_routes);
    const connectionLabels = new Map(data.connections);
    const connectionLabel = id => connectionLabels.get(id) ?? id;
    const mainRouteLabels = new Map(data.main_routes);
    const scenarioLabels = new Map(data.scenarios);
    const subscriptionLabels = new Map((data.subscription_groups ?? []).map(([id, name]) => [id, name]));
    const choicesByType = {
        route: data.main_routes,
        scenario: data.scenarios,
        subscription: subscriptionLabels,
    };
    let snapshot = data.snapshot;
    let draft;
    let taskId;
    let viewOnly = false;
    let readOnlySteps = false;
    let stateVersion = 0;
    let loading = false;
    let saving = false;
    let openPicker;
    let profileSettings;
    let profileLoad;
    const profileDrafts = new Map();
    const profileCards = new Map((data.profile_cards ?? []).map(card =>
        [card.id, {...card, profile_pool: true, steps: [], enabled: false}]));

    function element(tag, text = '', className = '') {
        const node = document.createElement(tag);
        node.className = className;
        node.textContent = text;
        return node;
    }

    function button(label, handler) {
        const node = element('button', translate(label), 'action-button');
        node.type = 'button';
        node.addEventListener('click', handler);
        return node;
    }

    function label(title, field) {
        const node = readOnlySteps
            ? element('div', translate(title), 'scheduler-view-field')
            : element('label', translate(title));
        node.append(field);
        return node;
    }

    function shownValue(value) {
        return element('span', String(value ?? '') || '—', 'scheduler-shown-value');
    }

    function select(options, current, onChange) {
        const selected = String(current ?? '');
        if (readOnlySteps) return shownValue(options.find(([value]) => value === selected)?.[1] ?? selected);
        const node = element('select', '', 'panel-select');
        for (const [value, name] of options) node.add(new Option(name, value));
        if (selected && !options.some(([value]) => value === selected)) node.add(new Option(selected, selected));
        node.value = selected;
        node.addEventListener('change', () => onChange(node.value));
        return node;
    }

    function groupScenarioOptions(select, pairs) {
        const selected = select.value;
        const options = new Map([...select.options].map((option, index) => [option.value, {option, index}]));
        for (const pair of pairs) {
            if (!pair.owned) continue;
            const primary = options.get(pair.primary);
            const reserve = options.get(pair.reserve);
            if (!primary || !reserve || primary.option.parentNode !== select || reserve.option.parentNode !== select) continue;
            const group = document.createElement('optgroup');
            group.label = pair.enabled ? pair.name : pair.name + ' · ' + translate('Отключено');
            select.insertBefore(group, primary.index < reserve.index ? primary.option : reserve.option);
            primary.option.textContent += ' · ' + translate('Основной');
            reserve.option.textContent += ' · ' + translate('Резервный');
            group.append(primary.option, reserve.option);
        }
        select.value = selected;
    }

    function field(spec, value, onInput) {
        if (spec.type === 'option') {
            return select(Object.entries(spec.options).map(([id, name]) => [id, translate(name)]), value, onInput);
        }
        const choices = spec.choices ?? choicesByType[spec.type];
        if (choices || spec.type === 'boolean') {
            const options = spec.type === 'boolean'
                ? Object.entries(spec.options).map(([id, name]) => [id, translate(name)])
                : choices;
            const onChange = spec.type === 'boolean'
                ? selected => onInput(selected === '' ? '' : selected === 'true')
                : onInput;
            const node = select([['', translate('Выберите значение')], ...options], value, onChange);
            if (readOnlySteps) return node;
            if (spec.type === 'scenario') groupScenarioOptions(node, snapshot.scenario_pairs ?? []);
            node.required = true;
            return node;
        }
        if (readOnlySteps) return shownValue(value);
        const node = element('input');
        node.required = true;
        node.type = ['integer', 'number'].includes(spec.type) ? 'number' : 'url';
        if (spec.type === 'number') node.step = 'any';
        if (spec.min != null) node.min = spec.min;
        if (spec.max != null) node.max = spec.max;
        node.value = value ?? '';
        node.addEventListener('input', () => onInput(node.type === 'number' ? node.valueAsNumber : node.value));
        return node;
    }

    function checkbox(name, onChange) {
        const box = element('input');
        box.type = 'checkbox';
        box.addEventListener('change', () => onChange(box.checked));
        const row = element('label');
        row.append(box, element('span', name));
        return {box, row};
    }

    function closePicker(restoreFocus = false) {
        if (!openPicker) return;
        const {menu, trigger} = openPicker;
        openPicker = null;
        menu.hidden = true;
        trigger.setAttribute('aria-expanded', 'false');
        if (restoreFocus) trigger.focus();
    }

    function picker(title, empty, id) {
        const panel = element('div', '', 'scheduler-picker');
        const heading = element('label', title);
        const anchor = element('div', '', 'scheduler-picker-anchor');
        const control = element('div', '', 'scheduler-picker-control');
        const chips = element('div', '', 'scheduler-picker-chips');
        const placeholder = element('span', translate(empty), 'scheduler-picker-placeholder');
        const trigger = element('button', '', 'scheduler-picker-trigger');
        trigger.type = 'button';
        trigger.id = 'scheduler-connections-toggle-' + id;
        heading.htmlFor = trigger.id;
        const menu = element('div', '', 'scheduler-picker-menu');
        menu.id = 'scheduler-connections-menu-' + id;
        menu.hidden = true;
        trigger.setAttribute('aria-expanded', 'false');
        trigger.setAttribute('aria-controls', menu.id);
        trigger.addEventListener('click', () => {
            if (openPicker?.panel === panel) {
                closePicker();
                return;
            }
            closePicker();
            openPicker = {panel, menu, trigger};
            trigger.setAttribute('aria-expanded', 'true');
            menu.hidden = false;
            menu.style.maxHeight = '';
            const bounds = control.getBoundingClientRect();
            const viewport = dialog.getBoundingClientRect();
            const below = viewport.bottom - bounds.bottom;
            const above = bounds.top - viewport.top;
            const openAbove = below < menu.offsetHeight + 8 && above > below;
            menu.classList.toggle('scheduler-picker-menu-above', openAbove);
            menu.style.maxHeight = Math.min(352, Math.max(0, (openAbove ? above : below) - 8)) + 'px';
            filter.focus({preventScroll: true});
        });
        control.addEventListener('click', event => {
            if (!event.target.closest('button')) trigger.click();
        });
        control.append(chips, trigger);
        anchor.append(control, menu);
        panel.append(heading, anchor);
        const filter = element('input');
        filter.type = 'search';
        filter.placeholder = translate('Фильтр по названию');
        filter.setAttribute('aria-label', filter.placeholder + ' · ' + title);
        filter.addEventListener('keydown', event => {
            if (event.key === 'Enter') event.preventDefault();
        });
        function chip(name, remove) {
            const tag = element('span', '', 'scheduler-picker-chip');
            const close = element('button', '×', 'scheduler-chip-remove');
            close.type = 'button';
            close.setAttribute('aria-label', translate('Убрать из выбора') + ' ' + name);
            close.addEventListener('click', () => {
                remove();
                trigger.focus();
            });
            tag.append(element('span', name), close);
            return tag;
        }
        return {panel, menu, filter, chips, placeholder, chip, trigger};
    }

    function connectionTree(inputs, index) {
        const selectedChannels = new Set(inputs.channels);
        const selectedSubscriptions = new Set(inputs.subscriptions);
        const selectedRoutes = new Set(inputs.routes);
        const subscriptions = new Map((data.subscription_groups ?? []).map(([id, name, members]) => [id, {name, members}]));
        for (const id of selectedSubscriptions) {
            if (!subscriptions.has(id)) subscriptions.set(id, {name: id, members: []});
        }
        const grouped = new Set([...subscriptions.values()].flatMap(({members}) => members));
        const channels = new Set(connectionLabels.keys());
        for (const name of selectedChannels) channels.add(name);
        const title = translate('Соединения, подписки и балансировщики');
        const allTitle = translate('Все соединения');
        const {panel, menu, filter, chips, placeholder, chip} =
            picker(title, 'Выберите соединение, подписку или балансировщик.', index);
        const all = checkbox(allTitle, checked => {
            inputs.all_connections = checked;
            syncSelection();
        });
        all.row.className = 'scheduler-select-all';
        const options = element('div', '', 'scheduler-options');
        const channelRows = [];
        const subscriptionRows = [];

        function setChannel(name, checked) {
            if (checked) selectedChannels.add(name);
            else selectedChannels.delete(name);
            inputs.channels = [...selectedChannels];
            syncSelection();
        }

        function setSubscription(id, checked) {
            if (checked) selectedSubscriptions.add(id);
            else selectedSubscriptions.delete(id);
            inputs.subscriptions = [...selectedSubscriptions];
            syncSelection();
        }

        function channelRow(name, subscription) {
            const control = checkbox(connectionLabel(name), checked => setChannel(name, checked));
            channelRows.push({...control, name, subscription});
            return control.row;
        }

        for (const name of channels) {
            if (!grouped.has(name)) options.append(channelRow(name, null));
        }
        for (const [id, {name, members}] of subscriptions) {
            const group = element('details', '', 'scheduler-subscription');
            const heading = element('summary');
            const control = checkbox(name, checked => setSubscription(id, checked));
            heading.append(control.row);
            group.append(heading);
            const children = members.map(member => channelRow(member, id));
            const body = element('div', '', 'scheduler-subscription-members');
            body.append(...children);
            if (!children.length) body.append(element('p', translate('Список пуст.'), 'hint'));
            group.append(body);
            options.append(group);
            subscriptionRows.push({id, name, members, group, box: control.box, openBeforeSearch: null});
        }
        const balanceOptions = new Map(balanceLabels);
        for (const id of selectedRoutes) if (!balanceOptions.has(id)) balanceOptions.set(id, id);
        const balanceGroup = element('div', '', 'scheduler-picker-balancers');
        const balanceTitle = translate('Балансировщики');
        balanceGroup.setAttribute('role', 'group');
        balanceGroup.setAttribute('aria-label', balanceTitle);
        balanceGroup.append(element('strong', balanceTitle));
        const balanceRows = [];
        function setRoute(id, checked) {
            if (checked) selectedRoutes.add(id);
            else selectedRoutes.delete(id);
            inputs.routes = [...selectedRoutes];
            syncSelection();
        }
        for (const [id, name] of balanceOptions) {
            const control = checkbox(name, checked => setRoute(id, checked));
            balanceGroup.append(control.row);
            balanceRows.push({...control, id, name});
        }
        if (balanceRows.length) options.append(balanceGroup);
        if (!options.childElementCount) options.append(element('p', translate('Список пуст.'), 'hint'));

        function syncSelection() {
            all.box.checked = inputs.all_connections;
            const tags = [];
            if (all.box.checked) {
                tags.push(chip(allTitle, () => {
                    inputs.all_connections = false;
                    syncSelection();
                }));
            } else {
                for (const id of selectedSubscriptions) {
                    tags.push(chip(subscriptions.get(id).name, () => setSubscription(id, false)));
                }
            }
            for (const {id, box, members} of subscriptionRows) {
                box.disabled = all.box.checked;
                box.checked = box.disabled || selectedSubscriptions.has(id);
                box.indeterminate = !box.checked && members.some(name => selectedChannels.has(name));
            }
            for (const {name, subscription, box} of channelRows) {
                box.disabled = all.box.checked || selectedSubscriptions.has(subscription);
                box.checked = box.disabled || selectedChannels.has(name);
                if (!box.disabled && box.checked) tags.push(chip(connectionLabel(name), () => setChannel(name, false)));
            }
            for (const {id, name, box} of balanceRows) {
                box.checked = selectedRoutes.has(id);
                if (box.checked) tags.push(chip(name, () => setRoute(id, false)));
            }
            chips.replaceChildren(...(tags.length ? tags : [placeholder]));
        }
        syncSelection();
        filter.addEventListener('input', () => {
            const term = filter.value.trim().toLocaleLowerCase();
            const matches = name => name.toLocaleLowerCase().includes(term);
            const matchesChannel = name => matches(name) || matches(connectionLabel(name));
            const matchingSubscriptions = new Set(subscriptionRows.filter(item => matches(item.name)).map(item => item.id));
            for (const item of subscriptionRows) {
                if (term && item.openBeforeSearch === null) item.openBeforeSearch = item.group.open;
                const matchMember = item.members.some(matchesChannel);
                item.group.hidden = !matchingSubscriptions.has(item.id) && !matchMember;
                if (term && matchMember && !matchingSubscriptions.has(item.id)) item.group.open = true;
                if (!term && item.openBeforeSearch !== null) {
                    item.group.open = item.openBeforeSearch;
                    item.openBeforeSearch = null;
                }
            }
            for (const {name, subscription, row} of channelRows) {
                row.hidden = !matchesChannel(name) && !matchingSubscriptions.has(subscription);
            }
            for (const {name, row} of balanceRows) row.hidden = !matches(name) && !matches(balanceTitle);
            balanceGroup.hidden = balanceRows.every(({row}) => row.hidden);
        });
        menu.append(all.row, filter, options);
        return panel;
    }

    function emptyStep(template) {
        const inputs = Object.fromEntries(Object.entries(data.templates[template].inputs)
            .map(([name, spec]) => [name, structuredClone(spec.default ?? '')]));
        return {id: '', template, inputs, conditions: [], next: ''};
    }

    function isFailoverTask(id) {
        return snapshot.scenario_pairs?.some(pair => pair.task_id === id) ?? false;
    }

    function taskTitle(task) {
        return task.profile_pool ? translate('Отбор серверов') + ' · ' + task.name : task.name;
    }

    function sourceName(item) {
        if (!item) return translate('Источник недоступен');
        const parts = [item.subscription, item.name];
        if (item.members && item.group !== item.name) parts.push(item.group);
        return parts.filter(Boolean).join(' · ') + (item.members ? ' (' + item.members.length + ')' : '');
    }

    function sourceCatalog() {
        return draft.profile_pool ? profileSettings.catalog : data.profile_catalog;
    }

    function probeOf(step) {
        return step.template === 'profile_probe' ? step :
            draft.steps.find(item => item.id === step.inputs.probe_step && item.template === 'profile_probe');
    }

    function poolOf(probe, catalog) {
        if (!probe) return;
        const {sources, profile, group} = probe.inputs;
        const managed = profileSettings && catalog === profileSettings.catalog;
        const own = catalog.groups.find(item => item.id === profile && item.group === group);
        // Keep legacy tasks and their published tags intact until the selection changes.
        if (!managed && profile && !sources?.length) {
            const old = data.profile_groups.find(item => item.id === profile && item.group === group);
            if (old && own) return {...old, keys: [own.key], label: sourceName(own), legacy: true, labels: new Map()};
            return;
        }
        if (!sources?.length) return;
        const options = new Map([...catalog.groups, ...catalog.servers].map(item => [item.key, item]));
        const selected = sources.map(key => options.get(key));
        if (selected.some(item => !item)) return;
        const base = managed ? own : selected[0];
        const included = new Set(selected.flatMap(item => item.members ?? [item.tag]));
        if (!included.size) return;
        const members = [...included];
        const labels = new Map(catalog.servers.map(server => [server.tag,
            managed && server.profile === profile ? server.raw : sourceName(server)]));
        const defaults = {...(base?.defaults ?? catalog.defaults)};
        // Provider-only URLs may not be inherited across VPN profiles.
        const external = managed ? catalog.servers.some(item => included.has(item.tag) && item.profile !== profile)
            : selected.length > 1;
        if (external && !defaults.address) defaults.address = catalog.defaults.address;
        defaults.expected = Math.min(defaults.expected, members.length);
        const original = managed && selected.length === 1 && selected[0] === base;
        if (!original && !included.has(defaults.fallback)) defaults.fallback = '';
        defaults.costs = Object.fromEntries(Object.entries(defaults.costs).filter(([tag]) => included.has(tag)));
        return {members, defaults, labels, keys: sources, label: selected.map(sourceName).join(' + '),
            host: base?.host || '', external};
    }

    function groupOf(step) {
        return poolOf(probeOf(step), sourceCatalog());
    }

    function groupInputs(template, values) {
        const inputs = emptyStep(template).inputs;
        for (const key of Object.keys(inputs)) {
            if (Object.hasOwn(values, key)) inputs[key] = structuredClone(values[key]);
        }
        return inputs;
    }

    function selectionSteps(values, sources, flow, owner = '', group = '') {
        return ['probe', 'rank'].map(key => {
            const template = 'profile_' + key;
            const route = flow?.find(entry => entry.id === key);
            const inputs = groupInputs(template, values);
            if (key === 'probe') Object.assign(inputs, {profile: owner, group, sources: [...sources]});
            else inputs.probe_step = 'probe';
            return {id: key, template, inputs, conditions: structuredClone(route?.conditions ?? []),
                next: route?.next ?? (key === 'probe' ? 'rank' : '')};
        });
    }

    function showGroup(item, switched = false) {
        const {group, name, values, flow, sources, copyFrom} = profileSettings;
        if (!profileDrafts.has(item.group)) {
            const current = item.group === group;
            const source = current ? values : copyFrom ? transferSelection(copyFrom, item.defaults, item.members) : item.defaults;
            const steps = selectionSteps(source, current ? sources : [item.key], current || copyFrom ? flow : null, taskId, item.group);
            profileDrafts.set(item.group, {profile_pool: true, name, interval: source.interval, steps});
        }
        draft = profileDrafts.get(item.group);
        if (switched) {
            const probe = draft.steps[0];
            probe.inputs.sources = [item.key];
            syncPoolLimits(probe, groupOf(probe));
        }
        editor.elements.interval.value = draft.interval;
        taskInfo.replaceChildren();
        if (viewOnly) taskInfo.append(label('Интервал, с', shownValue(draft.interval)));
        profileStatus.textContent = translate(item.group === group && profileSettings.custom
            ? 'Локальные настройки' : 'Настройки провайдера')
            + (profileSettings.pending ? ' · ' + translate('Черновик') : '');
        if (copyFrom) {
            profileStatus.textContent = translate('Исходная задача') + ' · ' + copyFrom.name + '. '
                + translate(transferHint)
                + (profileSettings.pending ? ' ' + translate('У получателя уже есть изменения в черновике.') : '');
        }
        renderSteps(true);
    }

    function openPool(id, view) {
        const url = new URL(location.href);
        url.searchParams.delete(view ? 'edit' : 'view_task');
        url.searchParams.set(view ? 'view_task' : 'edit', id);
        history.replaceState(history.state, '', url);
        showEditor(id, {requestedView: view});
    }

    function updateRankSources(id, group) {
        for (const item of draft.steps) {
            if (item.template !== 'profile_rank' || item.inputs.probe_step !== id) continue;
            item.inputs = group ? {...groupInputs(item.template, group.defaults), probe_step: id} : emptyStep(item.template).inputs;
        }
    }

    function syncPoolLimits(step, pool, previous) {
        if ((!step.inputs.address && pool.external) ||
                (previous?.external && previous.defaults.address === step.inputs.address)) {
            step.inputs.address = pool.defaults.address;
        }
        const migrate = tag => previous?.legacy ?
            sourceCatalog().servers.find(item => item.profile === previous.id && item.raw === tag)?.tag : tag;
        for (const rank of draft.steps) {
            if (rank.template !== 'profile_rank' || rank.inputs.probe_step !== step.id) continue;
            const values = rank.inputs;
            const fallback = migrate(values.fallback);
            if (values.fallback) {
                values.fallback = pool.members.includes(fallback) ? fallback : pool.defaults.fallback;
            }
            values.expected = Math.min(values.expected, pool.members.length);
            values.costs = Object.fromEntries(Object.entries(values.costs)
                .map(([tag, value]) => [migrate(tag), value]).filter(([tag]) => pool.members.includes(tag)));
        }
    }

    function changeSources(step, keys) {
        const previous = groupOf(step);
        const catalog = sourceCatalog();
        const own = draft.profile_pool && keys.length === 1 &&
            catalog.groups.find(item => item.key === keys[0] && item.id === taskId);
        if (own && own.group !== step.inputs.group) {
            showGroup(own, true);
            return;
        }
        if (!draft.profile_pool) Object.assign(step.inputs, {profile: '', group: ''});
        step.inputs.sources = keys;
        const pool = groupOf(step);
        if (pool && !previous && !draft.profile_pool) {
            Object.assign(step.inputs, groupInputs(step.template, pool.defaults), {sources: keys});
            updateRankSources(step.id, pool);
        } else if (pool) syncPoolLimits(step, pool, previous);
        renderSteps();
    }

    function sourcePicker(step, pool, title) {
        const catalog = sourceCatalog();
        const keys = new Set(pool?.keys ?? step.inputs.sources);
        const options = new Map([...catalog.groups, ...catalog.servers].map(item => [item.key, item]));
        const name = key => sourceName(options.get(key));
        if (readOnlySteps) {
            const row = label(title, shownValue([...keys].map(name).join(' · ')));
            row.classList.add('scheduler-profile-field', 'scheduler-profile-wide');
            return row;
        }
        const id = 'sources-' + draft.steps.indexOf(step);
        const {panel, menu, chips, placeholder, filter, chip, trigger} = picker(translate(title), 'Выберите группу или сервер', id);
        panel.classList.add('scheduler-profile-field', 'scheduler-profile-wide');
        panel.dataset.sources = '';
        const groups = new Set([...keys].flatMap(key => options.get(key)?.members ?? []));
        function toggle(key) {
            if (!keys.delete(key)) {
                const added = options.get(key);
                if (added.members) {
                    for (const value of keys) if (added.members.includes(options.get(value)?.tag)) keys.delete(value);
                }
                keys.add(key);
            }
            if (editorAlert.dataset.sourceError) {
                editorAlert.textContent = '';
                delete editorAlert.dataset.sourceError;
            }
            changeSources(step, [...keys]);
            document.getElementById(trigger.id)?.focus({preventScroll: true});
        }
        for (const key of keys) chips.append(chip(name(key), () => toggle(key)));
        if (!keys.size) chips.append(placeholder);
        const rows = [];
        const empty = element('p', translate('Нет совпадений'), 'hint');
        menu.append(filter);
        for (const [heading, items] of [['Группы', catalog.groups], ['Серверы', catalog.servers]]) {
            const list = element('div', '', 'scheduler-options');
            list.append(element('strong', translate(heading)));
            const entries = items.map(item => {
                const text = sourceName(item);
                const {box, row} = checkbox(text, () => toggle(item.key));
                box.value = item.key;
                box.disabled = groups.has(item.tag);
                box.checked = box.disabled || keys.has(item.key);
                list.append(row);
                return {box, row, search: text.toLocaleLowerCase()};
            });
            if (entries.length) {
                rows.push({list, entries});
                menu.append(list);
            }
        }
        menu.append(empty);
        empty.hidden = rows.length > 0;
        filter.addEventListener('input', () => {
            const query = filter.value.trim().toLocaleLowerCase();
            for (const {list, entries} of rows) {
                for (const entry of entries) entry.row.hidden = !entry.search.includes(query);
                list.hidden = entries.every(entry => entry.row.hidden);
            }
            empty.hidden = rows.some(item => !item.list.hidden);
        });
        filter.addEventListener('keydown', event => {
            if (event.key !== 'Enter' && event.key !== 'ArrowDown') return;
            event.preventDefault();
            const first = rows.flatMap(item => item.entries).find(item => !item.row.hidden && !item.box.disabled);
            if (event.key === 'Enter') first?.box.click();
            else first?.box.focus();
        });
        return panel;
    }

    function probeSelector(step, group) {
        const probes = draft.steps.slice(0, draft.steps.indexOf(step)).filter(item =>
            item.template === 'profile_probe' && groupOf(item));
        const choices = probes.map(item => [item.id, (draft.steps.indexOf(item) + 1) + '. ' + groupOf(item).label]);
        const placeholder = probes.length ? 'Выберите шаг проверки' : 'Сначала добавьте шаг проверки серверов профиля.';
        const input = select([['', translate(placeholder)], ...choices], group ? step.inputs.probe_step : '', id => {
            const selected = probes.find(item => item.id === id);
            if (selected && (!group || window.confirm(translate('Параметры выбранной группы заменят текущие настройки шага. Продолжить?')))) {
                step.inputs = {...groupInputs(step.template, groupOf(selected).defaults), probe_step: id};
            }
            renderSteps();
        });
        if (!readOnlySteps) {
            input.required = true;
            input.options[0].disabled = true;
        }
        return input;
    }

    function profileSublist(grid, title) {
        const details = element('details', '', 'scheduler-profile-sublist');
        const rows = element('div');
        details.append(element('summary', title), rows);
        grid.append(details);
        return rows;
    }

    function renderWeights(grid, title, values, {members, labels}) {
        const costs = profileSublist(grid, translate(title));
        const weights = new Map(Object.entries(values.costs));
        for (const tag of members) {
            const row = element(readOnlySteps ? 'div' : 'label', '', 'scheduler-profile-cost');
            row.append(element('span', labels.get(tag) ?? tag));
            if (readOnlySteps) row.append(shownValue(weights.get(tag) ?? 1));
            else {
                const weight = element('input');
                Object.assign(weight, {type: 'number', min: 0, max: 1000000, step: 'any',
                    placeholder: '1', value: weights.get(tag) ?? ''});
                weight.addEventListener('input', () => {
                    weight.setCustomValidity(weight.valueAsNumber === 0 ? translate('Поправка должна быть больше нуля.') : '');
                    if (weight.value === '') weights.delete(tag);
                    else weights.set(tag, weight.valueAsNumber);
                    values.costs = Object.fromEntries(weights);
                });
                row.append(weight);
            }
            costs.append(row);
        }
    }

    function profileField(grid, step, key, param, group) {
        const values = step.inputs;
        const type = param.type;
        if (type === 'profile' || type === 'group' || (type === 'probe_step' && draft.profile_pool)) return;
        if (type === 'sources') {
            grid.append(sourcePicker(step, group, param.label));
            if (group) {
                const rows = profileSublist(grid, translate('Серверов в пуле') + ' ' + group.members.length);
                for (const tag of group.members) rows.append(element('span', group.labels.get(tag) ?? tag));
            }
            return;
        }
        if (type === 'weights') {
            if (group) renderWeights(grid, param.label, values, group);
            return;
        }
        let input;
        if (type === 'probe_step') input = probeSelector(step, group);
        else if (!group) return;
        else if (type === 'fallback') {
            const tags = new Set([...group.members, group.defaults.fallback].filter(Boolean));
            if (values[key] && !tags.has(values[key])) tags.add(values[key]);
            input = select([['', translate('Нет')], ...Array.from(tags, tag => [tag, group.labels.get(tag) ?? outputLabel(tag, true)])],
                values[key], value => { values[key] = value; });
        } else if (type === 'delays') {
            input = readOnlySteps ? shownValue(values[key].join(', ')) : element('input');
            if (!readOnlySteps) {
                input.placeholder = translate('Через запятую');
                input.value = values[key].join(', ');
                input.addEventListener('input', () => {
                    const list = input.value.trim() ? input.value.split(',').map(Number) : [];
                    const valid = list.length <= 64 && list.every(ms => ms > 0 && ms <= 60000);
                    input.setCustomValidity(valid ? '' : translate('Укажите задержки от 0 до 60000 мс через запятую, не более 64 значений.'));
                    values[key] = list;
                });
            }
        } else {
            const display = readOnlySteps && type === 'probe_url' ? values[key] || group.host : values[key];
            input = field(param, display, value => { values[key] = value; });
            if (key === 'expected' && !readOnlySteps) input.max = group.members.length;
            if (type === 'probe_url' && !readOnlySteps) {
                Object.assign(input, {required: false, maxLength: 2048, placeholder: group.defaults.address || group.host});
            }
        }
        if (!readOnlySteps) input.name = key;
        const row = label(param.label, input);
        row.classList.add('scheduler-profile-field');
        if (['probe_step', 'probe_url'].includes(type)) row.classList.add('scheduler-profile-wide');
        if (['fallback', 'delays'].includes(type) || key === 'tolerance') row.classList.add('scheduler-profile-half');
        grid.append(row);
        if (type === 'probe_url') {
            const hint = [];
            if (!group.defaults.address) hint.push(translate('Адрес провайдера скрыт.'));
            if (!readOnlySteps) hint.push(translate('Оставьте поле пустым, чтобы использовать адрес провайдера.'));
            if (hint.length) grid.append(element('small', hint.join(' '), 'hint scheduler-profile-wide'));
        }
    }

    function profileControls() {
        const ready = !!profileSettings;
        runProfile.hidden = editProfile.hidden = !ready || !viewOnly;
        resetProfile.hidden = !ready || viewOnly || !profileSettings.custom || !!profileSettings.copyFrom;
        runProfile.disabled = saving || !snapshot.tasks[taskId] || snapshot.manual.includes(taskId)
            || snapshot.profile_running?.includes(taskId);
        editProfile.disabled = resetProfile.disabled = saving;
        saveTask.disabled = saving || (draft?.profile_pool && !ready);
    }

    async function readProfile(id, signal) {
        const response = await fetch(endpoint + '/profile?' + new URLSearchParams({id}), {
            cache: 'no-store', signal,
        });
        const result = await response.json();
        if (!response.ok || !result.ok || result.id !== id) throw new Error(result.message || 'Задача не найдена.');
        return result;
    }

    // Tags such as "proxy" are local to a profile. Different profiles can use
    // the same tag for unrelated servers, even inside one subscription.
    const transferHint = 'Параметры проверки и отбора заменят настройки задачи выбранного балансировщика после применения черновика. Состав, резерв и поправки берутся у получателя.';
    function transferSelection(source, target, members) {
        const {costs, fallback, address, ...values} = source.values;
        // A custom probe may contain a private path or a token. Do not send it via another pool.
        const transferable = address && address === source.defaults.address;
        return {...values, address: transferable ? address : target.address,
            expected: Math.min(values.expected, members.length),
            costs: target.costs, fallback: target.fallback};
    }

    function independentSelection(source, group) {
        const values = group ? transferSelection(source, group.defaults, group.members) : source.values;
        const steps = selectionSteps(values, group ? [group.key] : source.sources, source.flow);
        const pool = poolOf(steps[0], data.profile_catalog);
        if (!pool) throw new Error('Группа серверов изменилась. Обновите страницу.');
        const task = {name: taskTitle({...source, profile_pool: true}), interval: Math.ceil(values.interval), steps};
        if (group) return task;
        // A user task has no owning profile. Resolve local tags to stable
        // server keys before copying weights and the fallback.
        const byKey = new Map(data.profile_catalog.servers.map(server => [server.key, server.tag]));
        const tags = new Map(source.catalog.servers.map(server => [server.tag, byKey.get(server.key)]));
        const rank = steps[1].inputs;
        rank.expected = Math.min(rank.expected, pool.members.length);
        rank.fallback = tags.get(rank.fallback) || '';
        if (!pool.members.includes(rank.fallback)) rank.fallback = '';
        rank.costs = Object.fromEntries(Object.entries(rank.costs).map(([tag, value]) => [tags.get(tag), value])
            .filter(([tag]) => pool.members.includes(tag)));
        return task;
    }

    function copyTask(task, scenario) {
        const {name, interval, steps, owner_scenario: owner} = structuredClone(task);
        const copy = {name: translate('Копия') + ' · ' + name, interval, enabled: false, steps};
        if (scenario) {
            copy.owner_scenario = scenario;
            const targets = new Set(steps.filter(step => step.template === 'scenario').map(step => step.inputs.scenario));
            const previous = owner || (targets.size === 1 && [...targets][0]);
            for (const step of steps) {
                if (step.template === 'scenario' && step.inputs.scenario === previous) step.inputs.scenario = scenario;
                for (const condition of step.conditions) {
                    if (condition.output === 'scenario' && condition.value === previous) condition.value = scenario;
                }
            }
        }
        return copy;
    }

    async function loadProfile(id, copy) {
        const controller = new AbortController();
        profileLoad = controller;
        profileStatus.textContent = translate('Загрузка…');
        profileControls();
        try {
            const result = await readProfile(id, controller.signal);
            if (profileLoad !== controller) return;
            editorTitle.textContent = translate('Отбор серверов') + ' · ' + result.name;
            profileStatus.textContent = translate(result.custom ? 'Локальные настройки' : 'Настройки провайдера')
                + (result.pending ? ' · ' + translate('Черновик') : '');
            if (result.conflict) {
                editorAlert.textContent = translate('Подписка изменилась. Показаны текущие параметры группы. Проверьте их и сохраните заново.');
            }
            const item = result.catalog.groups.find(group => group.id === result.id && group.group === result.group);
            if (!item) throw new Error('Группа серверов изменилась. Обновите страницу.');
            if (copy) {
                if (result.conflict) throw new Error(editorAlert.textContent);
                result.values = transferSelection(copy, result.values, result.members);
                result.flow = copy.flow;
                result.copyFrom = copy;
            }
            profileSettings = result;
            showGroup(item);
        } catch (error) {
            if (profileLoad !== controller) return;
            profileSettings = null;
            profileStatus.textContent = '';
            editorAlert.textContent = translate(error.message);
        } finally {
            if (profileLoad === controller) profileControls();
        }
    }

    async function stageProfile(reset) {
        if (saving || viewOnly || !profileSettings) return;
        const {id, baseline} = profileSettings;
        const {profile, group, sources, ...probe} = draft.steps[0].inputs;
        const {probe_step, ...rank} = draft.steps[1].inputs;
        const body = new URLSearchParams({action: 'profile_pool_settings', id, group, baseline});
        if (reset) body.set('reset', '1');
        else {
            body.set('sources', JSON.stringify(sources));
            body.set('payload', JSON.stringify({interval: draft.interval, ...probe, ...rank}));
            body.set('flow', JSON.stringify(draft.steps.map(({id, next, conditions}) => ({id, next, conditions}))));
        }
        saving = true;
        steps.inert = true;
        profileControls();
        editorAlert.textContent = '';
        try {
            const response = await fetch('/api/actions/queue', {method: 'POST', body});
            const result = await response.json();
            if (!response.ok || !result.ok || !Number.isInteger(result.revision)) {
                throw new Error(result.message || 'Не удалось сохранить черновик.');
            }
            window.configurationDraft?.updateStatus(result);
            dialog.close();
            const marker = document.getElementById('balancer-draft-' + id);
            if (marker) {
                marker.hidden = !result.pending;
                readProfile(id, AbortSignal.timeout(6000)).then(item => {
                    if (marker.isConnected) marker.hidden = !item.pending;
                }).catch(() => {});
            }
        } catch (error) {
            editorAlert.textContent = translate(error.message);
            editorAlert.scrollIntoView({block: 'nearest'});
        } finally {
            saving = false;
            steps.inert = false;
            profileControls();
        }
    }

    function showEditor(id, {scenario, check, requestedView = false, copy} = {}) {
        const pool = profileCards.has(id) || id?.startsWith('pool-profile-') || !!snapshot.tasks[id]?.profile_pool;
        viewOnly = requestedView;
        readOnlySteps = viewOnly || isFailoverTask(id);
        taskId = id;
        const fixed = id === data.vpn_health_task_id;
        if (pool) {
            // A disabled profile can still have an editable policy without a running task.
            draft = {profile_pool: true, name: snapshot.tasks[id]?.name ?? profileCards.get(id)?.name ?? ''};
        } else if (id || copy) {
            draft = copy || structuredClone(snapshot.tasks[id]);
            // An empty saved address follows the feed. Show the current public
            // endpoint on every open, just as in the profile-owned task.
            for (const step of draft.steps) {
                if (step.template === 'profile_probe' && !step.inputs.address) {
                    step.inputs.address = groupOf(step)?.defaults.address || '';
                }
            }
        } else {
            const first = {...emptyStep(scenario ? 'scenario' : 'check'), id: 's1'};
            draft = {name: '', interval: 60, enabled: false, steps: [first]};
            if (scenario) {
                draft.owner_scenario = scenario;
                first.inputs.scenario = scenario;
            } else if (check) {
                draft.name = translate('Проверка') + ' ' + check.name;
                draft.interval = 120;
                first.inputs.address = 'https://www.gstatic.com/generate_204';
                first.inputs.all_connections = false;
                first.inputs[check.field] = [check.id];
            }
        }
        if (!pool) {
            editor.elements.name.value = draft.name;
            editor.elements.name.readOnly = fixed;
            editor.elements.interval.value = draft.interval;
            editor.elements.enabled.checked = draft.enabled;
        }
        dialog.classList.toggle('scheduler-profile', pool);
        settings.hidden = viewOnly;
        for (const input of [editor.elements.name, editor.elements.enabled]) {
            input.disabled = pool;
            input.closest('label').hidden = pool;
        }
        editor.elements.interval.step = pool ? 'any' : '1';
        editor.elements.interval.max = pool ? '86400' : '';
        taskInfo.hidden = !viewOnly;
        help.hidden = pool;
        profileStatus.hidden = !pool;
        profileLoad?.abort();
        profileLoad = profileSettings = null;
        profileDrafts.clear();
        profileControls();
        saveTask.textContent = translate(pool ? 'Сохранить в черновик' : 'Сохранить');
        addStep.hidden = fixed || readOnlySteps || pool;
        saveTask.hidden = viewOnly;
        closeTask.textContent = translate(viewOnly ? 'Закрыть' : 'Отмена');
        taskInfo.replaceChildren();
        if (viewOnly && !pool) taskInfo.append(
            label('Интервал, с', shownValue(draft.interval)),
            label('Расписание', shownValue(translate(draft.enabled ? 'Включено' : 'Отключено'))),
        );
        editorTitle.textContent = pool ? taskTitle(draft) : viewOnly
            ? translate('Шаги задачи') + ' · ' + taskTitle(draft)
            : translate(id ? 'Редактировать задачу' : 'Создать задачу');
        editorAlert.textContent = '';
        delete editorAlert.dataset.sourceError;
        if (copy && (pool ? copy.flow : copy.steps).some(step => step.conditions.some(rule => rule.reference))) {
            editorAlert.textContent = translate('Ссылки на опубликованные результаты сохранены. Проверьте задачи и серверы в условиях.');
        }
        steps.replaceChildren();
        if (pool) {
            editor.elements.interval.value = '';
            loadProfile(id, copy);
        }
        else renderSteps(copy ? true : draft.steps[0].id);
        if (!dialog.open) dialog.showModal();
        dialog.scrollTop = 0;
        (viewOnly || pool ? editorTitle : fixed ? editor.elements.interval : editor.elements.name).focus();
    }

    function stepLabel(step, index) {
        const spec = data.templates[step.template];
        const action = step.template === 'subscription_state' && typeof step.inputs.enabled === 'boolean'
            ? spec.inputs.enabled.options[step.inputs.enabled]
            : '';
        const title = action ? [translate(action), stepParameter(step)].filter(Boolean).join(' ') : translate(spec.name);
        return `${index + 1}. ${title}`;
    }

    function stepParameter(step) {
        switch (step.template) {
        case 'check':
            try {
                return new URL(step.inputs.address).hostname;
            } catch {
                return '';
            }
        case 'channel':
            return mainRouteLabels.get(step.inputs.route) ?? step.inputs.route?.replace(/^CHANNEL-/, '');
        case 'scenario':
            return scenarioLabels.get(step.inputs.scenario) ?? step.inputs.scenario;
        case 'failover_transition':
            return (scenarioLabels.get(step.inputs.scenario) ?? step.inputs.scenario)
                + ' · ' + (mainRouteLabels.get(step.inputs.route) ?? step.inputs.route?.replace(/^CHANNEL-/, ''));
        case 'subscription_status':
        case 'subscription_state':
            return subscriptionLabels.get(step.inputs.subscription) ?? step.inputs.subscription;
        case 'subscription_switch': {
            const source = subscriptionLabels.get(step.inputs.source_subscription) ?? step.inputs.source_subscription;
            const target = subscriptionLabels.get(step.inputs.target_subscription) ?? step.inputs.target_subscription;
            return [source, target].filter(Boolean).join(' → ');
        }
        }
    }

    function stepDestination(step, value, onChange) {
        const options = [['', translate('Завершить задачу')], ...draft.steps.map((item, index) =>
            [item.id, stepLabel(item, index)]).filter(([id]) => id !== step.id && (!draft.profile_pool || id === 'rank'))];
        const control = select(options, value, onChange);
        control.classList.add('scheduler-destination');
        return control;
    }

    function defaultConditionValue(type) {
        if (type === 'boolean') return true;
        if (type === 'scenario') return '';
        return 0;
    }

    function renderCondition(step, condition, spec) {
        const row = element('div', '', 'scheduler-condition scheduler-fields');
        const reference = condition.reference;
        const outputs = reference ? data.published_outputs : spec.outputs;
        const type = outputs[condition.output];
        const ops = [['eq', '='], ['ne', '≠'], ['lt', '<'], ['le', '≤'], ['gt', '>'], ['ge', '≥']];
        const setValue = value => { condition.value = value; };
        const value = type === 'boolean'
            ? select([['true', translate('Да')], ['false', translate('Нет')]], condition.value, v => setValue(v === 'true'))
            : field({type, choices: type === 'scenario' ? data.scenario_conditions : undefined}, condition.value, setValue);
        function setOutput(name, types) {
            condition.output = name;
            condition.op = 'eq';
            condition.value = defaultConditionValue(types[name]);
            renderSteps();
        }
        row.append(label('Источник значения', select([
            ['step', translate('Текущий шаг')],
            ['published', translate('Опубликованный результат')],
        ], reference ? 'published' : 'step', source => {
            if (source === 'published') {
                condition.reference = {task: '', channel: ''};
                setOutput(Object.keys(data.published_outputs)[0], data.published_outputs);
            } else {
                delete condition.reference;
                setOutput(Object.keys(spec.outputs)[0], spec.outputs);
            }
        })));
        if (reference) {
            const tasks = Object.entries(snapshot.tasks).map(([id, task]) => [id, taskTitle(task)]);
            if (!snapshot.tasks[reference.task] && profileCards.has(reference.task)) {
                tasks.push([reference.task, taskTitle(profileCards.get(reference.task)) + ' · ' + translate('Профиль неактивен')]);
            }
            const task = select([['', translate('Выберите задачу')], ...tasks], reference.task, v => {
                reference.task = v;
                reference.channel = '';
                if (snapshot.tasks[v]?.profile_pool) reference.step = 'probe';
                else delete reference.step;
                renderSteps();
            });
            const source = snapshot.tasks[reference.task];
            const sourceSteps = (source?.steps ?? []).flatMap((step, index) =>
                ['check', 'profile_probe'].includes(step.template) ? [[step.id, stepLabel(step, index) + ' · ' + step.id]] : []);
            const step = select([['', translate('Без указания шага')], ...sourceSteps], reference.step, v => {
                if (v) reference.step = v;
                else delete reference.step;
                renderSteps();
            });
            const probe = source?.steps.find(item => item.id === reference.step && item.template === 'profile_probe');
            const tags = source?.profile_pool ? source.profile_tags : probe && poolOf(probe, data.profile_catalog)?.members;
            const channels = tags ? new Map(tags.map(tag => [tag, outputLabel(tag, true, source)]))
                : new Map([...data.connections, ...balanceLabels]);
            const savedOutputs = reference.step
                ? snapshot.published_steps?.[reference.task]?.[reference.step]
                : snapshot.published?.[reference.task];
            const used = new Set(Object.keys(savedOutputs ?? {}));
            if (reference.channel) used.add(reference.channel);
            for (const name of used) {
                if (!channels.has(name)) channels.set(name, outputLabel(name, !!tags || profileCards.has(reference.task), source));
            }
            const channel = select([['', translate('Выберите источник результата')], ...channels], reference.channel,
                v => { reference.channel = v; });
            if (!readOnlySteps) task.required = channel.required = true;
            row.append(label('Задача-источник', task), label('Шаг-источник', step),
                label(tags ? 'Тег сервера' : 'Соединение или балансировщик', channel));
        }
        row.append(
            label('Если', select(Object.keys(outputs).map(name => [name, name]), condition.output, v => setOutput(v, outputs))),
            label('Сравнение', select(type === 'integer' ? ops : ops.slice(0, 2), condition.op, v => { condition.op = v; })),
            label('Значение', value),
            label('Перейти к', stepDestination(step, condition.next, v => { condition.next = v; })),
        );
        if (!readOnlySteps) row.append(
            button('Удалить условие', () => {
                step.conditions = step.conditions.filter(item => item !== condition);
                renderSteps();
            }),
        );
        return row;
    }

    function connectionSummary(inputs) {
        const targets = [
            ...(inputs.all_connections ? [translate('Все соединения')] : inputs.channels.map(connectionLabel)),
            ...inputs.subscriptions.map(id => subscriptionLabels.get(id) ?? id),
            ...inputs.routes.map(id => balanceLabels.get(id) ?? id),
        ];
        return label('Соединения, подписки и балансировщики', shownValue(targets.join(' · ')));
    }

    function renderSteps(openStep) {
        const fixed = taskId === data.vpn_health_task_id;
        closePicker();
        const expanded = new Set(Array.from(steps.querySelectorAll('.scheduler-step[open]'),
            card => card.dataset.stepId));
        const expandedLists = new Set(Array.from(steps.querySelectorAll('.scheduler-profile-sublist[open]'),
            list => list.closest('.scheduler-step').dataset.stepId));
        if (openStep === true) draft.steps.forEach(step => expanded.add(step.id));
        else if (openStep) expanded.add(openStep);
        steps.replaceChildren();
        for (const [index, step] of draft.steps.entries()) {
            const spec = data.templates[step.template];
            const card = element('details', '', 'scheduler-step');
            card.dataset.stepId = step.id;
            card.open = expanded.has(step.id);
            const head = element('summary');
            const title = document.createTextNode('');
            const parameter = element('span', '', 'scheduler-step-parameter');
            function updateHeading() {
                title.data = stepLabel(step, index);
                const hasAction = step.template === 'subscription_state' && typeof step.inputs.enabled === 'boolean';
                const value = hasAction ? '' : stepParameter(step);
                parameter.textContent = value ? ' · ' + value : '';
            }
            updateHeading();
            head.append(title, parameter);
            const profileStep = ['profile_probe', 'profile_rank'].includes(step.template);
            const groupData = profileStep ? groupOf(step) : null;
            const fields = element('div', '', profileStep ? 'scheduler-profile-grid' : 'scheduler-fields');
            fields.classList.toggle('scheduler-check-fields', step.template === 'check');
            const pickers = element('div', '', 'scheduler-fields scheduler-pickers');
            if (!draft.profile_pool) {
                const templates = Object.entries(data.templates)
                    .filter(([id, value]) => !(value.managed || value.legacy) || id === step.template);
                const template = select(templates.map(([id, value]) => [id, translate(value.name)]), step.template, id => {
                    if (step.template === 'profile_probe') updateRankSources(step.id);
                    Object.assign(step, {...emptyStep(id), id: step.id, next: step.next});
                    if (id === 'profile_rank') {
                        const probes = draft.steps.slice(0, index).filter(item => item.template === 'profile_probe' && groupOf(item));
                        if (probes.length === 1) {
                            step.inputs = {...groupInputs(id, groupOf(probes[0]).defaults), probe_step: probes[0].id};
                        }
                    }
                    renderSteps();
                });
                if (!readOnlySteps) template.disabled = fixed;
                const selector = label('Шаблон', template);
                if (profileStep) selector.classList.add('scheduler-profile-field', 'scheduler-profile-wide');
                fields.append(selector);
            }
            if (spec.help) fields.append(element('div', translate(spec.help), 'hint scheduler-profile-wide'));
            if (profileStep && !draft.profile_pool) fields.append(element('div',
                translate('Для условий этой задачи. Состав балансировщика не меняется.'), 'hint scheduler-profile-wide'));
            for (const [name, param] of Object.entries(spec.inputs)) {
                if (profileStep) {
                    profileField(fields, step, name, param, groupData);
                    continue;
                }
                if (param.type === 'choices' || name === 'all_connections') continue;
                const onChange = value => {
                    step.inputs[name] = value;
                    updateHeading();
                    if (step.template === 'subscription_state') {
                        for (const option of steps.querySelectorAll('.scheduler-destination option')) {
                            if (option.value !== step.id) continue;
                            const destination = option.closest('select');
                            const selected = destination.value;
                            option.replaceWith(new Option(title.data, option.value));
                            destination.value = selected;
                        }
                    }
                };
                const group = name === 'connection_status' ? pickers : fields;
                const input = field(param, step.inputs[name], onChange);
                if (!readOnlySteps) input.disabled = fixed && name === 'connection_status';
                const control = label(param.label, input);
                if (name === 'address') control.classList.add('scheduler-check-address');
                group.append(control);
            }
            card.append(head, fields);
            if (step.template === 'check') {
                if (readOnlySteps) {
                    pickers.prepend(connectionSummary(step.inputs));
                } else if (fixed) {
                    const scope = element('input');
                    scope.type = 'text';
                    scope.value = translate('Все соединения');
                    scope.readOnly = true;
                    pickers.prepend(label('Соединения и подписки', scope));
                } else {
                    pickers.prepend(connectionTree(step.inputs, index));
                }
                card.append(pickers);
            }
            for (const condition of step.conditions) card.append(renderCondition(step, condition, spec));
            const otherwise = stepDestination(step, step.next, value => { step.next = value; });
            const terminal = draft.profile_pool && step.template === 'profile_rank';
            if (!readOnlySteps) otherwise.disabled = fixed || terminal;
            card.append(label('Иначе', otherwise));
            if (!fixed && !readOnlySteps && !terminal) {
                const drop = button('Удалить шаг', () => {
                    if (step.template === 'profile_probe') updateRankSources(step.id);
                    draft.steps = draft.steps.filter(item => item !== step);
                    for (const item of draft.steps) {
                        if (item.next === step.id) item.next = '';
                        for (const condition of item.conditions) if (condition.next === step.id) condition.next = '';
                    }
                    renderSteps();
                });
                drop.disabled = draft.steps.length === 1;
                const actions = element('div', '', 'scheduler-step-actions');
                actions.append(button('Добавить условие', () => {
                    const output = Object.keys(spec.outputs)[0];
                    step.conditions.push({output, op: 'eq', value: defaultConditionValue(spec.outputs[output]), next: ''});
                    renderSteps();
                }));
                if (!draft.profile_pool) actions.append(drop);
                card.append(actions);
            }
            const sublist = card.querySelector('.scheduler-profile-sublist');
            if (sublist && expandedLists.has(step.id)) sublist.open = true;
            steps.append(card);
        }
    }

    const sourceLabels = new Map((data.profile_catalog?.servers ?? []).map(item => [item.tag, sourceName(item)]));

    function outputLabel(name, profilePool, task) {
        if (task?.profile_pool && Object.hasOwn(task.profile_labels ?? {}, name)) return task.profile_labels[name];
        const source = /^_*s-[a-f0-9]{24}$/.test(name);
        if (profilePool || source) {
            return sourceLabels.get(name) ?? (source ? translate('Источник недоступен') : name);
        }
        return balanceLabels.get(name) ?? connectionLabel(name);
    }

    function renderTrace(last, task) {
        const trace = element('div', '', 'scheduler-trace');
        for (const step of last.steps) {
            const {results, ...output} = step.output;
            const template = task.steps.find(item => item.id === step.step)?.template;
            const profilePool = template === 'profile_probe';
            if (template === 'profile_rank') {
                const selected = output.selected ?? [];
                const parts = [translate(data.templates.profile_rank.name),
                    translate('Выбрано серверов') + ' ' + (output.selected_count ?? selected.length)];
                if (task.profile_pool) parts.push(translate(!output.success ? 'Не удалось обновить состав'
                    : output.changed ? 'Состав изменён' : 'Состав не изменился'));
                else if (!output.success) parts.push(translate('Нет результатов проверки'));
                const summary = element('div', parts.join(' · '), 'hint');
                if (selected.length) summary.append(element('div', selected.map(tag => outputLabel(tag, true, task)).join(' · ')));
                if (step.error) summary.append(element('div', translate(step.error)));
                trace.append(summary);
                continue;
            }
            const stepName = profilePool ? translate(data.templates.profile_probe.name) : step.step;
            if (!results) {
                trace.append(element('div', stepName + ' · ' + (profilePool ? translate('Нет результатов проверки') : JSON.stringify(output))
                    + (step.error ? ' (' + translate(step.error) + ')' : ''), 'hint'));
                continue;
            }
            const counts = [
                translate('Доступно') + ' ' + output.successful_count,
                translate('Недоступно') + ' ' + output.failed_count,
            ];
            if (output.empty_subscriptions_count) {
                counts.push(translate('Подписок без соединений') + ' ' + output.empty_subscriptions_count);
            }
            const title = [stepName, ...counts].join(' · ');
            if (!Object.keys(results).length) {
                trace.append(element('div', title, 'hint'));
                continue;
            }
            const details = element('details');
            details.dataset.result = step.step;
            details.append(element('summary', title));
            const outcomes = element('ul', '', 'scheduler-outcomes');
            for (const [name, result] of Object.entries(results)) {
                const status = result.success ? result.time_ms + ' ' + translate('мс') : translate('Недоступно');
                const row = element('li');
                row.append(element('span', outputLabel(name, profilePool, task)), element('span', status));
                outcomes.append(row);
            }
            details.append(outcomes);
            trace.append(details);
        }
        return trace;
    }

    function renderVariables(outputs, profilePool, task) {
        const variables = element('ul', '', 'scheduler-outcomes');
        for (const [channel, output] of Object.entries(outputs)) {
            const item = element('li');
            const target = element('span', outputLabel(channel, profilePool, task));
            if (!profilePool && balanceLabels.has(channel)) target.title = channel;
            item.append(target, element('code', 'success = ' + output.success + ' · time_ms = ' + output.time_ms));
            variables.append(item);
        }
        return variables;
    }

    function syncChildren(parent, children) {
        const keep = new Set(children);
        for (const node of Array.from(parent.children)) if (!keep.has(node)) node.remove();
        children.forEach((node, index) => {
            if (parent.children[index] !== node) parent.insertBefore(node, parent.children[index] ?? null);
        });
    }

    function updateTrace(trace, last, task) {
        const next = last ? renderTrace(last, task) : null;
        const existing = new Map(Array.from(trace.querySelectorAll('details[data-result]'),
            details => [details.dataset.result, details]));
        const children = Array.from(next?.children ?? [], node => {
            const saved = existing.get(node.dataset.result);
            if (!saved) return node;
            saved.firstElementChild.textContent = node.firstElementChild.textContent;
            saved.lastElementChild.replaceWith(node.lastElementChild);
            return saved;
        });
        syncChildren(trace, children);
        trace.hidden = !children.length;
    }

    function createTaskRow(id, profilePool) {
        const row = element('article', '', 'scheduler-task');
        const title = element('strong'), status = element('span', '', 'hint');
        const actions = element('div', '', 'scheduler-actions');
        const run = button('Запустить', () => request({action: 'run', id}));
        if (profilePool) actions.append(button('Просмотр', () => openPool(id, true)));
        const edit = button('Редактировать', () => showEditor(id));
        const remove = button('Удалить', () => {
            if (window.confirm(translate('Удалить задачу?')))
                request({action: 'delete', id, revision: snapshot.tasks[id].revision});
        });
        const toggle = button('', () => {
            const task = snapshot.tasks[id];
            request({action: 'set_enabled', id, revision: task.revision, enabled: !task.enabled});
        });
        if (!profilePool) actions.append(toggle);
        actions.append(edit);
        if (!isFailoverTask(id) && !snapshot.tasks[id]?.steps.some(step => data.templates[step.template]?.managed)) {
            actions.append(button('Клонировать', () => chooseCopy(id, profilePool)));
        }
        actions.append(run);
        if (!profilePool && id !== data.vpn_health_task_id) actions.append(remove);
        const trace = element('div', '', 'scheduler-trace');
        trace.hidden = true;
        const published = element('details', '', 'scheduler-trace');
        const variables = element('div');
        published.append(element('summary', translate('Опубликованные переменные')),
            element('div', translate('ID задачи') + ' ' + id, 'hint'), variables);
        row.append(title, status, actions, trace, published);
        return {row, title, status, run, remove, edit, toggle, trace, published, variables};
    }

    function renderList() {
        const focused = document.activeElement;
        const tasks = new Map(Object.entries(snapshot.tasks));
        // Keep each imported profile editable without scheduling or starting an idle VPN.
        for (const [id, card] of profileCards) if (!tasks.has(id)) tasks.set(id, card);
        for (const id of taskRows.keys()) if (!tasks.has(id)) taskRows.delete(id);
        const children = Array.from(tasks, ([id, task]) => {
            if (!taskRows.has(id)) taskRows.set(id, createTaskRow(id, task.profile_pool));
            const card = taskRows.get(id);
            const running = snapshot.running === id || snapshot.profile_running?.includes(id);
            const idle = !Object.hasOwn(snapshot.tasks, id);
            const status = idle ? 'Профиль неактивен' : running ? 'Выполняется'
                : snapshot.manual.includes(id) ? 'В очереди' : task.enabled ? 'Включено' : 'Отключено';
            card.title.textContent = taskTitle(task);
            card.status.textContent = `${translate(status)} · ${task.interval} ${translate('сек.')}`;
            card.run.disabled = idle || running || snapshot.manual.includes(id);
            card.remove.disabled = running;
            card.toggle.textContent = translate(task.enabled ? 'Отключить' : 'Включить');
            const last = snapshot.latest[id];
            const traceVersion = JSON.stringify(last);
            if (traceVersion !== card.traceVersion) {
                updateTrace(card.trace, last, task);
                card.traceVersion = traceVersion;
            }
            const perStep = snapshot.published_steps?.[id] ?? {};
            const published = snapshot.published?.[id] ?? {};
            const version = JSON.stringify([task.revision, perStep, published]);
            if (version !== card.publishedVersion) {
                const outcomes = [];
                for (const [index, step] of task.steps.entries()) {
                    if (!perStep[step.id] || !Object.keys(perStep[step.id]).length) continue;
                    outcomes.push(element('div', stepLabel(step, index) + ' · ' + step.id, 'hint'),
                        renderVariables(perStep[step.id], step.template === 'profile_probe', task));
                }
                if (!outcomes.length && Object.keys(published).length) {
                    const hasProbe = task.steps.some(step => step.template === 'profile_probe');
                    outcomes.push(renderVariables(published, hasProbe, task));
                }
                card.published.hidden = !outcomes.length;
                card.variables.replaceChildren(...outcomes);
                card.publishedVersion = version;
            }
            return card.row;
        });
        if (!children.length) children.push(element('p', translate('В расписании пока нет заданий.'), 'hint'));
        syncChildren(list, children);
        if (dialog.open && draft?.profile_pool) profileControls();
        if (list.contains(focused) && document.activeElement !== focused) focused.focus({preventScroll: true});
    }

    async function request(payload) {
        if (saving) return;
        stateVersion++;
        saving = true;
        const message = payload.action === 'save' || dialog.open ? editorAlert : alert;
        if (dialog.open && draft?.profile_pool) profileControls();
        message.textContent = '';
        try {
            const response = await fetch(endpoint, {method: 'POST', headers: {'Content-Type': 'application/json'},
                body: JSON.stringify(payload)});
            const body = await response.json();
            if (!response.ok) throw new Error(translate(body.message));
            snapshot = body.snapshot;
            renderList();
            if (payload.action === 'save') dialog.close();
        } catch (error) {
            message.textContent = error.message || translate('Не удалось сохранить задачу.');
        } finally {
            saving = false;
            if (dialog.open && draft?.profile_pool) profileControls();
        }
    }

    addTask?.addEventListener('click', () => showEditor(null));
    editor.elements.interval.addEventListener('input', () => {
        if (draft.profile_pool) draft.interval = editor.elements.interval.valueAsNumber;
    });
    editProfile.addEventListener('click', () => openPool(taskId, false));
    runProfile.addEventListener('click', () => request({action: 'run', id: taskId}));
    resetProfile.addEventListener('click', () => stageProfile(true));
    function dismissEditor() {
        if (!saving) dialog.close();
    }
    closeTask.addEventListener('click', dismissEditor);
    dialog.addEventListener('close', () => {
        profileLoad?.abort();
        profileLoad = profileSettings = null;
        profileDrafts.clear();
        closePicker();
        viewOnly = readOnlySteps = false;
        if (data.embedded) return;
        const url = new URL(location.href);
        const editorKeys = ['edit', 'create_scenario', 'create_balancer', 'check_profile', 'view_task'];
        if (editorKeys.some(key => url.searchParams.has(key))) {
            for (const key of editorKeys) url.searchParams.delete(key);
            history.replaceState(history.state, '', url);
        }
        (taskRows.get(taskId)?.edit ?? addTask).focus({preventScroll: true});
    });
    dialog.addEventListener('cancel', event => {
        if (saving) event.preventDefault();
    });
    function onBackdrop(event) {
        if (event.target !== dialog) return false;
        const bounds = dialog.getBoundingClientRect();
        return event.clientX < bounds.left || event.clientX >= bounds.right ||
            event.clientY < bounds.top || event.clientY >= bounds.bottom;
    }
    let pressedOutside = false;
    dialog.addEventListener('pointerdown', event => { pressedOutside = onBackdrop(event); });
    dialog.addEventListener('click', event => {
        if (pressedOutside && onBackdrop(event)) dismissEditor();
        pressedOutside = false;
    });
    function dismissPicker(event) {
        if (openPicker && !openPicker.panel.contains(event.target)) closePicker();
    }
    document.addEventListener('pointerdown', dismissPicker);
    document.addEventListener('focusin', dismissPicker);
    editor.addEventListener('keydown', event => {
        if (event.key === 'Escape' && openPicker) {
            event.preventDefault();
            closePicker(true);
        }
    });
    addStep.addEventListener('click', () => {
        if (readOnlySteps || draft.profile_pool) return;
        let index = 1;
        while (draft.steps.some(item => item.id === `s${index}`)) index++;
        const step = {...emptyStep('check'), id: `s${index}`};
        const previous = draft.steps.at(-1);
        if (previous && !previous.next) previous.next = step.id;
        draft.steps.push(step);
        renderSteps(step.id);
        steps.lastElementChild.querySelector('summary').focus();
    });
    steps.addEventListener('invalid', event => {
        for (let card = event.target.closest('details'); card && steps.contains(card); card = card.parentElement.closest('details')) {
            card.open = true;
        }
    }, true);
    editor.addEventListener('submit', event => {
        event.preventDefault();
        if (viewOnly) return;
        const invalid = draft.steps.findIndex(step => step.template === 'profile_probe' && !groupOf(step));
        if (invalid >= 0) {
            const step = draft.steps[invalid];
            const card = steps.children[invalid];
            card.open = true;
            editorAlert.dataset.sourceError = 'true';
            editorAlert.textContent = translate(step.inputs.sources?.length ? 'Источник недоступен' : 'Выберите группу или сервер');
            card.querySelector('[data-sources] .scheduler-picker-trigger').focus();
            return;
        }
        if (draft.profile_pool) return stageProfile(false);
        draft.name = editor.elements.name.value;
        draft.interval = editor.elements.interval.valueAsNumber;
        draft.enabled = editor.elements.enabled.checked;
        request({action: 'save', id: taskId, revision: draft.revision, task: draft});
    });
    if (data.embedded) {
        document.addEventListener('click', event => {
            const trigger = event.target.closest('button[data-balancer-task]');
            if (trigger) showEditor(trigger.dataset.balancerTask);
        });
        return;
    }

    const cloneDialog = document.getElementById('scheduler-clone-dialog');
    const cloneForm = cloneDialog.querySelector('form');
    const destination = cloneForm.elements.destination;
    const cloneError = document.getElementById('scheduler-clone-error');
    const cloneNext = cloneForm.querySelector('[type=submit]');
    let cloning;
    function describeDestination() {
        const value = destination.value;
        let hint = 'Откроется копия с выключенным расписанием. Перед сохранением можно изменить шаги и источники.';
        if (value.startsWith('pool-')) hint = transferHint;
        if (value.startsWith('check:')) hint = 'Отдельная задача проверит серверы выбранной группы. Результаты можно использовать в условиях. Состав балансировщика не меняется.';
        if (value.startsWith('scenario:')) hint = 'Копия появится в выбранном сценарии. Расписание выключено. После включения задача выполняется независимо от активного сценария.';
        document.getElementById('scheduler-clone-hint').textContent = value ? translate(hint) : '';
        cloneNext.disabled = !value;
        cloneError.textContent = '';
    }
    function chooseCopy(id, managed) {
        const task = snapshot.tasks[id] || profileCards.get(id);
        cloning = {id, managed, task, controller: new AbortController()};
        document.getElementById('scheduler-clone-source').textContent = taskTitle(task);
        destination.replaceChildren(new Option(translate('Выберите назначение'), ''));
        destination.options[0].disabled = true;
        if (managed) {
            const pools = element('optgroup');
            pools.label = translate('Балансировщики подписок');
            for (const [key, card] of profileCards) {
                if (id === key) continue;
                const group = data.profile_catalog.groups.find(item => item.id === key);
                if (group) pools.append(new Option([group.subscription, card.name].filter(Boolean).join(' · '), key));
            }
            if (pools.childElementCount) destination.append(pools);
        }
        const checks = element('optgroup');
        checks.label = translate('Проверка балансировщика');
        if (managed || (task.steps.length === 1 && task.steps[0].template === 'check')) {
            for (const group of data.profile_catalog.groups) {
                if (!group.id) checks.append(new Option(group.name, 'check:' + group.key));
            }
        }
        if (checks.childElementCount) destination.append(checks);
        const scenarios = element('optgroup');
        scenarios.label = translate('Сценарии');
        for (const [key, name] of scenarioLabels) scenarios.append(new Option(name, 'scenario:' + key));
        if (scenarios.childElementCount) destination.append(scenarios);
        destination.add(new Option(translate('Отдельная задача'), 'standalone'));
        destination.disabled = false;
        destination.value = '';
        describeDestination();
        cloneDialog.showModal();
    }
    destination.addEventListener('change', describeDestination);
    cloneForm.querySelector('[type=button]').addEventListener('click', () => cloneDialog.close());
    cloneDialog.addEventListener('close', () => {
        cloning?.controller.abort();
        cloning = null;
    });
    cloneForm.addEventListener('submit', async event => {
        event.preventDefault();
        if (!cloning || !destination.value || cloneNext.disabled) return;
        const {id, managed, task, controller} = cloning;
        const target = destination.value;
        cloneNext.disabled = destination.disabled = true;
        cloneError.textContent = translate('Загрузка…');
        try {
            const source = managed ? await readProfile(id, controller.signal) : task;
            if (!cloneDialog.open || controller.signal.aborted) return;
            if (source.conflict) throw new Error('Сначала обновите настройки исходной задачи.');
            const pool = target.startsWith('pool-');
            const scenario = target.startsWith('scenario:') ? target.slice(9) : '';
            const group = target.startsWith('check:') && data.profile_catalog.groups.find(item => item.key === target.slice(6));
            const copy = pool ? source : copyTask(managed ? independentSelection(source, group) : source, scenario);
            if (group) {
                copy.name = translate('Копия') + ' · ' + group.name;
                if (!managed) Object.assign(copy.steps[0].inputs,
                    {routes: [group.group], channels: [], subscriptions: [], all_connections: false});
            }
            cloneDialog.close();
            showEditor(pool ? target : null, {copy});
        } catch (error) {
            if (controller.signal.aborted) return;
            cloneError.textContent = translate(error.message);
            cloneNext.disabled = destination.disabled = false;
        }
    });
    renderList();
    const params = new URLSearchParams(location.search);
    const viewTask = params.get('view_task');
    const edit = params.get('edit');
    const scenario = params.get('create_scenario');
    const balancer = params.get('create_balancer');
    const profile = params.get('check_profile');
    if (viewTask) {
        if (Object.hasOwn(snapshot.tasks, viewTask) || viewTask.startsWith('pool-profile-')) showEditor(viewTask, {requestedView: true});
        else alert.textContent = translate('Задача не найдена.');
    } else if (edit && (Object.hasOwn(snapshot.tasks, edit) || edit.startsWith('pool-profile-'))) {
        showEditor(edit);
    } else if (scenario) {
        if (scenarioLabels.has(scenario)) showEditor(null, {scenario});
        else alert.textContent = translate('Сценарий не найден.');
    } else if (balancer !== null) {
        if (balanceLabels.has(balancer)) {
            showEditor(null, {check: {field: 'routes', id: balancer, name: balanceLabels.get(balancer)}});
        } else alert.textContent = translate('Балансировщик не найден.');
    } else if (profile !== null) {
        if (profile.startsWith('profile-') && connectionLabels.has(profile)) {
            showEditor(null, {check: {field: 'channels', id: profile, name: connectionLabel(profile)}});
        } else alert.textContent = translate('Соединение не найдено');
    }
    setInterval(async () => {
        if (document.hidden || loading || saving) return;
        loading = true;
        const version = stateVersion;
        try {
            const response = await fetch(endpoint, {cache: 'no-store', signal: AbortSignal.timeout(6000)});
            if (response.ok) {
                const next = await response.json();
                if (version === stateVersion && JSON.stringify(next) !== JSON.stringify(snapshot)) {
                    snapshot = next;
                    renderList();
                }
            }
        } catch (_) {
            // Keep the editor contents during a temporary loss of the panel.
        } finally {
            loading = false;
        }
    }, 2500);
})();
