(() => {
    const data = JSON.parse(document.getElementById('scheduler-data').textContent);
    const translate = text => window.uiText ? window.uiText(text) : text;
    const editor = document.getElementById('scheduler-editor');
    const list = document.getElementById('scheduler-list');
    const steps = document.getElementById('scheduler-steps');
    const alert = document.getElementById('scheduler-error');
    const endpoint = '/api/scheduler';
    let snapshot = data.snapshot;
    let draft;
    let taskId;
    let stateVersion = 0;
    let loading = false;
    let saving = false;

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
        const node = element('label', translate(title));
        node.append(field);
        return node;
    }

    function select(options, current, onChange) {
        const node = element('select', '', 'panel-select');
        const selected = String(current ?? '');
        for (const [value, name] of options) node.add(new Option(name, value));
        if (selected && !options.some(([value]) => value === selected)) node.add(new Option(selected, selected));
        node.value = selected;
        node.addEventListener('change', () => onChange(node.value));
        return node;
    }

    function field(spec, value, onInput) {
        if (spec.type === 'option') {
            return select(Object.entries(spec.options).map(([id, name]) => [id, translate(name)]), value, onInput);
        }
        if (spec.type === 'channel' || spec.type === 'scenario') {
            const choices = spec.type === 'channel' ? data.channels : data.scenarios;
            const node = select([['', translate('Выберите значение')], ...choices], value, onInput);
            node.required = true;
            return node;
        }
        const node = element('input');
        node.required = true;
        node.type = spec.type === 'integer' ? 'number' : 'url';
        if (spec.min != null) node.min = spec.min;
        if (spec.max != null) node.max = spec.max;
        node.value = value ?? '';
        node.addEventListener('input', () => onInput(spec.type === 'integer' ? node.valueAsNumber : node.value));
        return node;
    }

    function picker(spec, value, onChange, connectionInputs) {
        const selected = new Set(value);
        const choices = new Map(data[spec.source]);
        for (const id of selected) if (!choices.has(id)) choices.set(id, id);
        const title = translate(spec.label);
        const panel = element('details', '', 'scheduler-picker');
        const summary = element('summary');
        const allTitle = translate('Все соединения');
        const updateSummary = () => {
            summary.textContent = connectionInputs?.all_connections
                ? allTitle : title + (selected.size ? ' (' + selected.size + ')' : '');
        };
        updateSummary();
        panel.append(summary);
        const explicit = element('div');
        if (connectionInputs) {
            const all = element('input');
            all.type = 'checkbox';
            all.checked = connectionInputs.all_connections;
            explicit.hidden = all.checked;
            all.addEventListener('change', () => {
                connectionInputs.all_connections = all.checked;
                explicit.hidden = all.checked;
                updateSummary();
            });
            const option = element('label', '', 'scheduler-select-all');
            option.append(all, element('span', allTitle));
            panel.append(option);
        }
        panel.append(explicit);
        if (!choices.size) {
            explicit.append(element('p', translate('Список пуст.'), 'hint'));
            return panel;
        }
        const filter = element('input');
        filter.type = 'search';
        filter.placeholder = translate('Фильтр по названию');
        filter.setAttribute('aria-label', filter.placeholder + ' · ' + title);
        const options = element('div', '', 'scheduler-options');
        for (const [id, name] of choices) {
            const box = element('input');
            box.type = 'checkbox';
            box.checked = selected.has(id);
            box.addEventListener('change', () => {
                if (box.checked) selected.add(id);
                else selected.delete(id);
                onChange([...selected]);
                updateSummary();
            });
            const option = element('label');
            option.append(box, element('span', name));
            options.append(option);
        }
        filter.addEventListener('input', () => {
            const term = filter.value.trim().toLocaleLowerCase();
            for (const option of options.children) {
                option.hidden = !option.textContent.toLocaleLowerCase().includes(term);
            }
        });
        explicit.append(filter, options);
        return panel;
    }

    function emptyStep(template) {
        const inputs = Object.fromEntries(Object.entries(data.templates[template].inputs)
            .map(([name, spec]) => [name, spec.default ?? '']));
        return {id: '', template, inputs, conditions: [], next: ''};
    }

    function showEditor(id) {
        taskId = id;
        draft = id ? structuredClone(snapshot.tasks[id])
            : {name: '', interval: 60, enabled: false, steps: [{...emptyStep('check'), id: 's1'}]};
        editor.elements.name.value = draft.name;
        editor.elements.interval.value = draft.interval;
        editor.elements.enabled.checked = draft.enabled;
        editor.hidden = false;
        alert.textContent = '';
        renderSteps();
        editor.elements.name.focus();
    }

    function stepLabel(step, index) {
        return `${index + 1}. ${translate(data.templates[step.template].name)}`;
    }

    function destination(step, value, onChange) {
        const options = [['', translate('Завершить задачу')], ...draft.steps.map((item, index) =>
            [item.id, stepLabel(item, index)]).filter(([id]) => id !== step.id)];
        return select(options, value, onChange);
    }

    function renderCondition(step, condition, spec) {
        const row = element('div', '', 'scheduler-condition scheduler-fields');
        const reference = condition.reference;
        const outputs = reference ? data.published_outputs : spec.outputs;
        const boolean = outputs[condition.output] === 'boolean';
        const ops = [['eq', '='], ['ne', '≠'], ['lt', '<'], ['le', '≤'], ['gt', '>'], ['ge', '≥']];
        const value = boolean
            ? select([['true', translate('Да')], ['false', translate('Нет')]], condition.value, v => { condition.value = v === 'true'; })
            : field({type: 'integer'}, condition.value, v => { condition.value = v; });
        function setOutput(name, types) {
            condition.output = name;
            condition.op = 'eq';
            condition.value = types[name] === 'boolean' ? true : 0;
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
                renderSteps();
            });
            const channels = new Map(data.connections);
            for (const name of Object.keys(snapshot.published?.[reference.task] ?? {})) channels.set(name, name);
            const channel = select([['', translate('Выберите соединение')], ...channels], reference.channel,
                v => { reference.channel = v; });
            task.required = channel.required = true;
            row.append(label('Задача-источник', task), label('Соединение', channel));
        }
        row.append(
            label('Если', select(Object.keys(outputs).map(name => [name, name]), condition.output, v => setOutput(v, outputs))),
            label('Сравнение', select(boolean ? ops.slice(0, 2) : ops, condition.op, v => { condition.op = v; })),
            label('Значение', value),
            label('Перейти к', destination(step, condition.next, v => { condition.next = v; })),
            button('Удалить условие', () => {
                step.conditions = step.conditions.filter(item => item !== condition);
                renderSteps();
            }),
        );
        return row;
    }

    function renderSteps() {
        steps.replaceChildren();
        for (const [index, step] of draft.steps.entries()) {
            const spec = data.templates[step.template];
            const card = element('section', '', 'scheduler-step');
            const head = element('header');
            const drop = button('Удалить шаг', () => {
                draft.steps = draft.steps.filter(item => item !== step);
                for (const item of draft.steps) {
                    if (item.next === step.id) item.next = '';
                    for (const condition of item.conditions) if (condition.next === step.id) condition.next = '';
                }
                renderSteps();
            });
            drop.disabled = draft.steps.length === 1;
            head.append(element('strong', stepLabel(step, index)), drop);
            const fields = element('div', '', 'scheduler-fields');
            const pickers = element('div', '', 'scheduler-fields scheduler-pickers');
            fields.append(label('Шаблон', select(Object.entries(data.templates).map(([id, value]) => [id, translate(value.name)]), step.template, id => {
                Object.assign(step, {...emptyStep(id), id: step.id, next: step.next});
                renderSteps();
            })));
            for (const [name, param] of Object.entries(spec.inputs)) {
                if (name === 'all_connections') continue;
                const onChange = value => { step.inputs[name] = value; };
                if (param.type === 'choices') {
                    pickers.append(picker(param, step.inputs[name], onChange, name === 'channels' ? step.inputs : null));
                } else {
                    const group = name === 'connection_status' ? pickers : fields;
                    group.append(label(param.label, field(param, step.inputs[name], onChange)));
                }
            }
            card.append(head, fields);
            if (pickers.childElementCount) card.append(pickers);
            for (const condition of step.conditions) card.append(renderCondition(step, condition, spec));
            card.append(label('Иначе', destination(step, step.next, value => { step.next = value; })));
            card.append(button('Добавить условие', () => {
                const output = Object.keys(spec.outputs)[0];
                step.conditions.push({output, op: 'eq', value: spec.outputs[output] === 'boolean' ? true : 0, next: ''});
                renderSteps();
            }));
            steps.append(card);
        }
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
            details.append(element('summary', title));
            const outcomes = element('ul', '', 'scheduler-outcomes');
            for (const [name, result] of Object.entries(results)) {
                const status = result.success ? result.time_ms + ' ' + translate('мс') : translate('Недоступно');
                const row = element('li');
                row.append(element('span', name), element('span', status));
                outcomes.append(row);
            }
            details.append(outcomes);
            trace.append(details);
        }
        return trace;
    }

    function renderList() {
        list.replaceChildren();
        const tasks = Object.entries(snapshot.tasks);
        if (!tasks.length) list.append(element('p', translate('В расписании пока нет заданий.'), 'hint'));
        for (const [id, task] of tasks) {
            const row = element('article', '', 'scheduler-task');
            const status = snapshot.running === id ? 'Выполняется'
                : snapshot.manual.includes(id) ? 'В очереди' : task.enabled ? 'Включено' : 'Отключено';
            row.append(element('strong', task.name), element('span', `${translate(status)} · ${task.interval} ${translate('сек.')}`, 'hint'));
            const actions = element('div', '', 'scheduler-actions');
            const run = button('Запустить', () => request({action: 'run', id}));
            run.disabled = snapshot.running === id || snapshot.manual.includes(id);
            const remove = button('Удалить', () => {
                if (window.confirm(translate('Удалить задачу?'))) request({action: 'delete', id, revision: task.revision});
            });
            remove.disabled = snapshot.running === id;
            actions.append(button('Редактировать', () => showEditor(id)), run, remove);
            row.append(actions);
            const last = snapshot.latest[id];
            if (last) row.append(renderTrace(last));
            const published = Object.entries(snapshot.published?.[id] ?? {});
            if (published.length) {
                const details = element('details', '', 'scheduler-trace');
                details.append(element('summary', translate('Опубликованные переменные')),
                    element('div', translate('ID задачи') + ' ' + id, 'hint'));
                const variables = element('ul', '', 'scheduler-outcomes');
                for (const [channel, output] of published) {
                    const item = element('li');
                    item.append(element('span', channel),
                        element('code', 'success = ' + output.success + ' · time_ms = ' + output.time_ms));
                    variables.append(item);
                }
                details.append(variables);
                row.append(details);
            }
            list.append(row);
        }
    }

    async function request(payload) {
        if (saving) return;
        stateVersion++;
        saving = true;
        alert.textContent = '';
        try {
            const response = await fetch(endpoint, {method: 'POST', headers: {'Content-Type': 'application/json'},
                body: JSON.stringify(payload)});
            const body = await response.json();
            if (!response.ok) throw new Error(translate(body.message));
            snapshot = body.snapshot;
            if (payload.action === 'save') editor.hidden = true;
            renderList();
        } catch (error) {
            alert.textContent = error.message || translate('Не удалось сохранить задачу.');
        } finally {
            saving = false;
        }
    }

    document.getElementById('scheduler-add').addEventListener('click', () => showEditor(null));
    document.getElementById('scheduler-cancel').addEventListener('click', () => { editor.hidden = true; });
    document.getElementById('scheduler-add-step').addEventListener('click', () => {
        let index = 1;
        while (draft.steps.some(item => item.id === `s${index}`)) index++;
        const step = {...emptyStep('check'), id: `s${index}`};
        const previous = draft.steps.at(-1);
        if (previous && !previous.next) previous.next = step.id;
        draft.steps.push(step);
        renderSteps();
    });
    editor.addEventListener('submit', event => {
        event.preventDefault();
        draft.name = editor.elements.name.value;
        draft.interval = editor.elements.interval.valueAsNumber;
        draft.enabled = editor.elements.enabled.checked;
        request({action: 'save', id: taskId, revision: draft.revision, task: draft});
    });
    renderList();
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
