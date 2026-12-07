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
    const addSubscriptionFailover = document.getElementById('scheduler-add-subscription-failover');
    const addStep = document.getElementById('scheduler-add-step');
    const saveTask = document.getElementById('scheduler-save');
    const closeTask = document.getElementById('scheduler-cancel');
    const taskRows = new Map();
    const list = document.getElementById('scheduler-list');
    const steps = document.getElementById('scheduler-steps');
    const alert = document.getElementById('scheduler-error');
    const endpoint = '/api/scheduler';
    const balanceLabels = new Map(data.balance_routes);
    const mainRouteLabels = new Map(data.main_routes);
    const scenarioLabels = new Map(data.scenarios);
    const subscriptionLabels = new Map((data.subscription_groups ?? []).map(([id, name]) => [id, name]));
    const subscriptionRoutes = data.subscription_routes ?? [];
    const hasSubscriptionFailover = Boolean(data.templates.subscription_status && data.templates.subscription_switch);
    let snapshot = data.snapshot;
    let draft;
    let taskId;
    let viewOnly = false;
    let readOnlySteps = false;
    let stateVersion = 0;
    let loading = false;
    let saving = false;
    let openPicker;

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
        const node = readOnlySteps || field.classList.contains('scheduler-shown-value')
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

    function field(spec, value, onInput, choices) {
        if (spec.type === 'option') {
            return select(Object.entries(spec.options).map(([id, name]) => [id, translate(name)]), value, onInput);
        }
        if (choices || spec.type === 'route' || spec.type === 'scenario') {
            const options = choices ?? (spec.type === 'route' ? data.main_routes : data.scenarios);
            const node = select([['', translate('Выберите значение')], ...options], value, onInput);
            if (readOnlySteps) return node;
            if (spec.type === 'scenario') groupScenarioOptions(node, snapshot.scenario_pairs ?? []);
            node.required = true;
            return node;
        }
        if (readOnlySteps) return shownValue(value);
        const node = element('input');
        node.required = true;
        node.type = spec.type === 'integer' ? 'number' : 'url';
        if (spec.min != null) node.min = spec.min;
        if (spec.max != null) node.max = spec.max;
        node.value = value ?? '';
        node.addEventListener('input', () => onInput(spec.type === 'integer' ? node.valueAsNumber : node.value));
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

    function connectionTree(inputs, index) {
        const selectedChannels = new Set(inputs.channels);
        const selectedSubscriptions = new Set(inputs.subscriptions);
        const selectedRoutes = new Set(inputs.routes);
        const subscriptions = new Map((data.subscription_groups ?? []).map(([id, name, members]) => [id, {name, members}]));
        for (const id of selectedSubscriptions) {
            if (!subscriptions.has(id)) subscriptions.set(id, {name: id, members: []});
        }
        const grouped = new Set([...subscriptions.values()].flatMap(({members}) => members));
        const channels = new Set(data.connections.map(([id]) => id));
        for (const name of selectedChannels) channels.add(name);
        const title = translate('Соединения, подписки и балансировщики');
        const allTitle = translate('Все соединения');
        const panel = element('div', '', 'scheduler-picker');
        const heading = element('label', title);
        const anchor = element('div', '', 'scheduler-picker-anchor');
        const control = element('div', '', 'scheduler-picker-control');
        const chips = element('div', '', 'scheduler-picker-chips');
        const placeholder = element('span', translate('Выберите соединение, подписку или балансировщик.'), 'scheduler-picker-placeholder');
        const trigger = element('button', '', 'scheduler-picker-trigger');
        trigger.type = 'button';
        trigger.id = 'scheduler-connections-toggle-' + index;
        heading.htmlFor = trigger.id;
        const menu = element('div', '', 'scheduler-picker-menu');
        menu.id = 'scheduler-connections-menu-' + index;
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
            const control = checkbox(name, checked => setChannel(name, checked));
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
                if (!box.disabled && box.checked) tags.push(chip(name, () => setChannel(name, false)));
            }
            for (const {id, name, box} of balanceRows) {
                box.checked = selectedRoutes.has(id);
                if (box.checked) tags.push(chip(name, () => setRoute(id, false)));
            }
            chips.replaceChildren(...(tags.length ? tags : [placeholder]));
        }
        syncSelection();

        const filter = element('input');
        filter.type = 'search';
        filter.placeholder = translate('Фильтр по названию');
        filter.setAttribute('aria-label', filter.placeholder + ' · ' + title);
        filter.addEventListener('keydown', event => {
            if (event.key === 'Enter') event.preventDefault();
        });
        filter.addEventListener('input', () => {
            const term = filter.value.trim().toLocaleLowerCase();
            const matches = name => name.toLocaleLowerCase().includes(term);
            const matchingSubscriptions = new Set(subscriptionRows.filter(item => matches(item.name)).map(item => item.id));
            for (const item of subscriptionRows) {
                if (term && item.openBeforeSearch === null) item.openBeforeSearch = item.group.open;
                const matchMember = item.members.some(matches);
                item.group.hidden = !matchingSubscriptions.has(item.id) && !matchMember;
                if (term && matchMember && !matchingSubscriptions.has(item.id)) item.group.open = true;
                if (!term && item.openBeforeSearch !== null) {
                    item.group.open = item.openBeforeSearch;
                    item.openBeforeSearch = null;
                }
            }
            for (const {name, subscription, row} of channelRows) {
                row.hidden = !matches(name) && !matchingSubscriptions.has(subscription);
            }
            for (const {name, row} of balanceRows) row.hidden = !matches(name) && !matches(balanceTitle);
            balanceGroup.hidden = balanceRows.every(({row}) => row.hidden);
        });
        menu.append(all.row, filter, options);
        return panel;
    }

    function emptyStep(template) {
        const inputs = Object.fromEntries(Object.entries(data.templates[template].inputs)
            .map(([name, spec]) => [name, spec.default ?? '']));
        return {id: '', template, inputs, conditions: [], next: ''};
    }

    function subscriptionFailoverDraft() {
        const source = {...emptyStep('subscription_status'), id: 'source-status'};
        const reserve = {...emptyStep('subscription_status'), id: 'reserve-status'};
        const transition = {...emptyStep('subscription_switch'), id: 'switch-subscription'};
        source.conditions.push({output: 'ended', op: 'eq', value: true, next: reserve.id});
        reserve.conditions.push({output: 'usable', op: 'eq', value: true, next: transition.id});
        return {name: translate('Смена подписки по окончании'), interval: 60, enabled: false, steps: [source, reserve, transition]};
    }

    function subscriptionFailoverSteps() {
        const source = draft.steps.find(step => step.id === 'source-status' && step.template === 'subscription_status');
        const reserve = draft.steps.find(step => step.id === 'reserve-status' && step.template === 'subscription_status');
        const transition = draft.steps.find(step => step.id === 'switch-subscription' && step.template === 'subscription_switch');
        if (source && reserve && transition &&
            source.inputs.subscription === transition.inputs.source_subscription &&
            reserve.inputs.subscription === transition.inputs.target_subscription) {
            return {source, reserve, transition};
        }
    }

    function targetSubscriptionRoutes(subscription) {
        return subscriptionRoutes.filter(([, , owner]) => owner === subscription);
    }

    function selectSubscriptionField(step, name, spec, onInput, pair) {
        const isSource = step === pair?.source;
        const isReserve = step === pair?.reserve;
        const isSwitch = step.template === 'subscription_switch';
        const value = step.inputs[name];
        if (spec.type === 'subscription_route') {
            const options = targetSubscriptionRoutes(step.inputs.target_subscription);
            if (value && !options.some(([id]) => id === value) && mainRouteLabels.has(value)) {
                options.push([value, mainRouteLabels.get(value)]);
            }
            return field(spec, value, onInput, options);
        }
        if (step === pair?.transition) return shownValue(subscriptionLabels.get(value) ?? value);
        const excluded = isSource ? pair.reserve.inputs.subscription
            : isReserve ? pair.source.inputs.subscription
            : isSwitch ? step.inputs[name === 'source_subscription' ? 'target_subscription' : 'source_subscription']
            : null;
        const options = [...subscriptionLabels].filter(([id]) => id !== excluded || id === value);
        return field(spec, value, selected => {
            onInput(selected);
            if (isSource) pair.transition.inputs.source_subscription = selected;
            if (isReserve) pair.transition.inputs.target_subscription = selected;
            const transition = isReserve ? pair.transition : isSwitch && name === 'target_subscription' ? step : null;
            if (transition && !targetSubscriptionRoutes(selected).some(([id]) => id === transition.inputs.target_route)) {
                transition.inputs.target_route = '';
            }
            if (isSource || isReserve || isSwitch) renderSteps(step.id, name);
        }, options);
    }

    function isFailoverTask(id) {
        return snapshot.scenario_pairs?.some(pair => pair.task_id === id) ?? false;
    }

    function showEditor(id, scenario = null, requestedView = false, subscriptionFailover = false) {
        viewOnly = requestedView;
        readOnlySteps = viewOnly || isFailoverTask(id);
        taskId = id;
        const fixed = id === data.vpn_health_task_id;
        if (id) {
            draft = structuredClone(snapshot.tasks[id]);
        } else if (subscriptionFailover) {
            draft = subscriptionFailoverDraft();
        } else {
            const first = {...emptyStep(scenario ? 'scenario' : 'check'), id: 's1'};
            draft = {name: '', interval: 60, enabled: false, steps: [first]};
            if (scenario) {
                draft.owner_scenario = scenario;
                first.inputs.scenario = scenario;
            }
        }
        editor.elements.name.value = draft.name;
        editor.elements.name.readOnly = fixed;
        editor.elements.interval.value = draft.interval;
        editor.elements.enabled.checked = draft.enabled;
        settings.hidden = viewOnly;
        taskInfo.hidden = !viewOnly;
        addStep.hidden = fixed || readOnlySteps;
        saveTask.hidden = viewOnly;
        closeTask.textContent = translate(viewOnly ? 'Закрыть' : 'Отмена');
        taskInfo.replaceChildren();
        if (viewOnly) taskInfo.append(
            label('Интервал, с', shownValue(draft.interval)),
            label('Расписание', shownValue(translate(draft.enabled ? 'Включено' : 'Отключено'))),
        );
        editorTitle.textContent = viewOnly
            ? translate('Шаги задачи') + ' · ' + draft.name
            : translate(id ? 'Редактировать задачу' : 'Создать задачу');
        editorAlert.textContent = '';
        steps.replaceChildren();
        renderSteps(draft.steps[0].id);
        if (subscriptionFailover) {
            for (const card of steps.children) card.open = true;
        }
        dialog.showModal();
        dialog.scrollTop = 0;
        (viewOnly ? editorTitle : fixed ? editor.elements.interval : editor.elements.name).focus();
    }

    function stepLabel(step, index) {
        return `${index + 1}. ${translate(data.templates[step.template].name)}`;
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
            return subscriptionLabels.get(step.inputs.subscription) ?? step.inputs.subscription;
        case 'subscription_switch': {
            const source = subscriptionLabels.get(step.inputs.source_subscription) ?? step.inputs.source_subscription;
            const target = subscriptionLabels.get(step.inputs.target_subscription) ?? step.inputs.target_subscription;
            return [source, target].filter(Boolean).join(' → ');
        }
        }
    }

    function destination(step, value, onChange) {
        const options = [['', translate('Завершить задачу')], ...draft.steps.map((item, index) =>
            [item.id, stepLabel(item, index)]).filter(([id]) => id !== step.id)];
        return select(options, value, onChange);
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
        const value = type === 'boolean'
            ? select([['true', translate('Да')], ['false', translate('Нет')]], condition.value, v => { condition.value = v === 'true'; })
            : field({type}, condition.value, v => { condition.value = v; });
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
            const tasks = Object.entries(snapshot.tasks).map(([id, task]) => [id, task.name]);
            const task = select([['', translate('Выберите задачу')], ...tasks], reference.task, v => {
                reference.task = v;
                reference.channel = '';
                delete reference.step;
                renderSteps();
            });
            const sourceSteps = (snapshot.tasks[reference.task]?.steps ?? []).flatMap((step, index) =>
                step.template === 'check' ? [[step.id, stepLabel(step, index) + ' · ' + step.id]] : []);
            const step = select([['', translate('Без указания шага')], ...sourceSteps], reference.step, v => {
                if (v) reference.step = v;
                else delete reference.step;
                renderSteps();
            });
            const channels = new Map([...data.connections, ...balanceLabels]);
            const savedOutputs = reference.step
                ? snapshot.published_steps?.[reference.task]?.[reference.step]
                : snapshot.published?.[reference.task];
            for (const name of Object.keys(savedOutputs ?? {})) {
                if (!channels.has(name)) channels.set(name, name);
            }
            const channel = select([['', translate('Выберите источник результата')], ...channels], reference.channel,
                v => { reference.channel = v; });
            if (!readOnlySteps) task.required = channel.required = true;
            row.append(label('Задача-источник', task), label('Шаг-источник', step), label('Соединение или балансировщик', channel));
        }
        row.append(
            label('Если', select(Object.keys(outputs).map(name => [name, name]), condition.output, v => setOutput(v, outputs))),
            label('Сравнение', select(type === 'integer' ? ops : ops.slice(0, 2), condition.op, v => { condition.op = v; })),
            label('Значение', value),
            label('Перейти к', destination(step, condition.next, v => { condition.next = v; })),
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
            ...(inputs.all_connections ? [translate('Все соединения')] : inputs.channels),
            ...inputs.subscriptions.map(id => subscriptionLabels.get(id) ?? id),
            ...inputs.routes.map(id => balanceLabels.get(id) ?? id),
        ];
        return label('Соединения, подписки и балансировщики', shownValue(targets.join(' · ')));
    }

    function renderSteps(openStep, focusInput) {
        const fixed = taskId === data.vpn_health_task_id;
        const subscriptionPair = subscriptionFailoverSteps();
        let focused;
        closePicker();
        const expanded = new Set(Array.from(steps.querySelectorAll('.scheduler-step[open]'),
            card => card.dataset.stepId));
        if (openStep) expanded.add(openStep);
        steps.replaceChildren();
        for (const [index, step] of draft.steps.entries()) {
            const spec = data.templates[step.template];
            const card = element('details', '', 'scheduler-step');
            card.dataset.stepId = step.id;
            card.open = expanded.has(step.id);
            const head = element('summary', stepLabel(step, index));
            const parameter = element('span', '', 'scheduler-step-parameter');
            function updateParameter() {
                const value = stepParameter(step);
                parameter.textContent = value ? ' · ' + value : '';
            }
            updateParameter();
            head.append(parameter);
            const fields = element('div', '', 'scheduler-fields');
            fields.classList.toggle('scheduler-check-fields', step.template === 'check');
            const pickers = element('div', '', 'scheduler-fields scheduler-pickers');
            const templates = Object.entries(data.templates).filter(([id, value]) => !value.managed || id === step.template);
            const template = select(templates.map(([id, value]) => [id, translate(value.name)]), step.template, id => {
                Object.assign(step, {...emptyStep(id), id: step.id, next: step.next});
                renderSteps();
            });
            if (!readOnlySteps) template.disabled = fixed;
            fields.append(label('Шаблон', template));
            for (const [name, param] of Object.entries(spec.inputs)) {
                if (param.type === 'choices' || param.type === 'boolean') continue;
                const onChange = value => {
                    step.inputs[name] = value;
                    updateParameter();
                };
                const group = name === 'connection_status' ? pickers : fields;
                const isSubscription = param.type === 'subscription' || param.type === 'subscription_route';
                const input = isSubscription
                    ? selectSubscriptionField(step, name, param, onChange, subscriptionPair)
                    : field(param, step.inputs[name], onChange);
                if (!readOnlySteps) input.disabled = fixed && name === 'connection_status';
                const title = step === subscriptionPair?.source && name === 'subscription' ? 'Основная подписка'
                    : step === subscriptionPair?.reserve && name === 'subscription' ? 'Резервная подписка' : param.label;
                const control = label(title, input);
                if (step.id === openStep && name === focusInput) focused = input;
                if (name === 'address') control.classList.add('scheduler-check-address');
                if (param.type === 'subscription_route' && step.inputs.target_subscription &&
                    !targetSubscriptionRoutes(step.inputs.target_subscription).length) {
                    const hint = element('span', translate('Создайте балансировщик для резервной подписки.'), 'hint');
                    hint.id = `scheduler-subscription-route-hint-${index}`;
                    input.setAttribute('aria-describedby', hint.id);
                    control.append(hint);
                }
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
            const otherwise = destination(step, step.next, value => { step.next = value; });
            if (!readOnlySteps) otherwise.disabled = fixed;
            card.append(label('Иначе', otherwise));
            if (!fixed && !readOnlySteps) {
                const drop = button('Удалить шаг', () => {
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
                }), drop);
                card.append(actions);
            }
            steps.append(card);
        }
        focused?.focus({preventScroll: true});
    }

    function renderTrace(last) {
        const trace = element('div', '', 'scheduler-trace');
        for (const step of last.steps) {
            const {results, ...output} = step.output;
            if (!results) {
                trace.append(element('div', step.step + ' · ' + JSON.stringify(output) + (step.error ? ' (' + step.error + ')' : ''), 'hint'));
                continue;
            }
            const counts = [
                translate('Доступно') + ' ' + output.successful_count,
                translate('Недоступно') + ' ' + output.failed_count,
            ];
            if (output.empty_subscriptions_count) {
                counts.push(translate('Подписок без соединений') + ' ' + output.empty_subscriptions_count);
            }
            const title = [step.step, ...counts].join(' · ');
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
                row.append(element('span', balanceLabels.get(name) ?? name), element('span', status));
                outcomes.append(row);
            }
            details.append(outcomes);
            trace.append(details);
        }
        return trace;
    }

    function renderVariables(outputs) {
        const variables = element('ul', '', 'scheduler-outcomes');
        for (const [channel, output] of Object.entries(outputs)) {
            const item = element('li');
            const target = element('span', balanceLabels.get(channel) ?? channel);
            if (balanceLabels.has(channel)) target.title = channel;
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

    function updateTrace(trace, last) {
        const next = last ? renderTrace(last) : null;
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

    function createTaskRow(id) {
        const row = element('article', '', 'scheduler-task');
        const title = element('strong'), status = element('span', '', 'hint');
        const actions = element('div', '', 'scheduler-actions');
        const run = button('Запустить', () => request({action: 'run', id}));
        const edit = button('Редактировать', () => showEditor(id));
        const remove = button('Удалить', () => {
            if (window.confirm(translate('Удалить задачу?')))
                request({action: 'delete', id, revision: snapshot.tasks[id].revision});
        });
        const toggle = button('', () => {
            const task = snapshot.tasks[id];
            request({action: 'set_enabled', id, revision: task.revision, enabled: !task.enabled});
        });
        actions.append(toggle, edit, run);
        if (id !== data.vpn_health_task_id) actions.append(remove);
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
        const tasks = Object.entries(snapshot.tasks);
        for (const id of taskRows.keys()) if (!Object.hasOwn(snapshot.tasks, id)) taskRows.delete(id);
        const children = tasks.map(([id, task]) => {
            if (!taskRows.has(id)) taskRows.set(id, createTaskRow(id));
            const card = taskRows.get(id);
            const status = snapshot.running === id ? 'Выполняется'
                : snapshot.manual.includes(id) ? 'В очереди' : task.enabled ? 'Включено' : 'Отключено';
            card.title.textContent = task.name;
            card.status.textContent = `${translate(status)} · ${task.interval} ${translate('сек.')}`;
            card.run.disabled = snapshot.running === id || snapshot.manual.includes(id);
            card.remove.disabled = snapshot.running === id;
            card.toggle.textContent = translate(task.enabled ? 'Отключить' : 'Включить');
            const last = snapshot.latest[id];
            const traceVersion = JSON.stringify(last);
            if (traceVersion !== card.traceVersion) {
                updateTrace(card.trace, last);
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
                        renderVariables(perStep[step.id]));
                }
                if (!outcomes.length && Object.keys(published).length) outcomes.push(renderVariables(published));
                card.published.hidden = !outcomes.length;
                card.variables.replaceChildren(...outcomes);
                card.publishedVersion = version;
            }
            return card.row;
        });
        if (!children.length) children.push(element('p', translate('В расписании пока нет заданий.'), 'hint'));
        syncChildren(list, children);
        if (list.contains(focused) && document.activeElement !== focused) focused.focus({preventScroll: true});
    }

    async function request(payload) {
        if (saving) return;
        stateVersion++;
        saving = true;
        const message = payload.action === 'save' ? editorAlert : alert;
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
        }
    }

    addTask.addEventListener('click', () => showEditor(null));
    addSubscriptionFailover.hidden = !hasSubscriptionFailover;
    addSubscriptionFailover.addEventListener('click', () => showEditor(null, null, false, true));
    function dismissEditor() {
        if (!saving) dialog.close();
    }
    closeTask.addEventListener('click', dismissEditor);
    dialog.addEventListener('close', () => {
        closePicker();
        const url = new URL(location.href);
        const editorKeys = ['edit', 'create_scenario', 'view_task', 'preset'];
        if (editorKeys.some(key => url.searchParams.has(key))) {
            for (const key of editorKeys) url.searchParams.delete(key);
            history.replaceState(history.state, '', url);
        }
        const trigger = !taskId && subscriptionFailoverSteps() ? addSubscriptionFailover : addTask;
        (taskRows.get(taskId)?.edit ?? trigger).focus();
        viewOnly = readOnlySteps = false;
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
        if (readOnlySteps) return;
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
        const card = event.target.closest('.scheduler-step');
        if (card) card.open = true;
    }, true);
    editor.addEventListener('submit', event => {
        event.preventDefault();
        if (viewOnly) return;
        draft.name = editor.elements.name.value;
        draft.interval = editor.elements.interval.valueAsNumber;
        draft.enabled = editor.elements.enabled.checked;
        request({action: 'save', id: taskId, revision: draft.revision, task: draft});
    });
    renderList();
    const params = new URLSearchParams(location.search);
    const viewTask = params.get('view_task');
    const edit = params.get('edit');
    const scenario = params.get('create_scenario');
    if (viewTask) {
        if (Object.hasOwn(snapshot.tasks, viewTask)) showEditor(viewTask, null, true);
        else alert.textContent = translate('Задача не найдена.');
    } else if (edit && Object.hasOwn(snapshot.tasks, edit)) {
        showEditor(edit);
    } else if (scenario) {
        if (data.scenarios.some(([key]) => key === scenario)) showEditor(null, scenario);
        else alert.textContent = translate('Сценарий не найден.');
    } else if (params.get('preset') === 'subscription-failover' && hasSubscriptionFailover) {
        showEditor(null, null, false, true);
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
