// Run with node --test tests/scheduler_profile_ui.test.cjs and Playwright installed.
// No panel, VPN endpoints or router are contacted. All requests are intercepted.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const {execFileSync} = require('node:child_process');
const path = require('node:path');
let chromium;
try { ({chromium} = require('playwright')); }
catch (error) { if (error.code !== 'MODULE_NOT_FOUND') throw error; }

const read = name => fs.readFileSync(path.join(__dirname, '../vendor/panel/panel', name), 'utf8');
const id = 'pool-profile-abc-plan';
const name = 'Авто-выбор · Включено';
const members = ['Отключено', 'LOADBALANCE', '🇸🇪 SWE, 3', 'V'.repeat(160)];
const values = {interval: 120, timeout_ms: 5000, sampling: 10, mode: 'burst', parallel: 4, expected: 2,
    max_rtt_ms: 300, tolerance: 15, baselines: [10, 25.5], costs: {Отключено: 1.5},
    fallback: 'LOADBALANCE', address: ''};
const group = 'auto & ' + 'Группа'.repeat(16);
const pool = {id, group, name, ok: true, host: 'probe.example', members, baseline: 'rev 1', custom: true,
    pending: true, values, defaults: {...values, fallback: 'backup'}};
const source = {id, group, name, subscription: 'Подписка', members, defaults: pool.defaults, host: pool.host};
const alternative = {...source, group: 'secondary', members: ['west', 'east'],
    defaults: {...values, interval: 35, costs: {}, fallback: 'east', address: 'https://probe.example/check'}};
const other = {...alternative, id: id + '-disabled', name: 'Профиль B', group: 'auto-B'};
const groups = [source, alternative, other];
const profile_cards = [source, other].map(({id, name, defaults}) => ({id, name, interval: defaults.interval}));
function catalog(owner) {
    const defaults = {...values, address: 'https://public.test/ping', costs: {}, expected: 1, fallback: ''};
    const servers = [{key: 's-standalone', tag: 's-standalone', raw: 'FR', name: 'France', subscription: '', profile: ''}];
    const pools = groups.map((item, index) => {
        const members = item.members.map((raw, i) => {
            const key = 's-' + index + '-' + i;
            const tag = owner === item.id ? raw : key;
            servers.push({key, tag, raw, name: item.name + ' · ' + raw, subscription: item.subscription, profile: item.id});
            return tag;
        });
        const fallback = owner === item.id ? item.defaults.fallback : members[1];
        return {...item, key: 'g-' + index, members, defaults: {...item.defaults,
            fallback, costs: index ? {} : {[members[0]]: 1.5}}};
    });
    pools.push({id: '', name: 'LOADBALANCE', group: 'LOADBALANCE', key: 'g-all', members: [pools[0].members[0], 's-standalone'],
        subscription: '', host: 'public.test', defaults});
    return {groups: pools, servers, defaults};
}
const flow = [{id: 'probe', next: 'rank', conditions: []}, {id: 'rank', next: '', conditions: []}];
const task = {name, interval: 120, enabled: true, profile_pool: true, profile_tags: members,
    steps: flow.map(step => ({...step, template: 'profile_' + step.id}))};
const snapshot = {tasks: {[id]: task}, latest: {}, manual: [], profile_running: []};

function testPage(language) {
    // Use the real schema and localized HTML to catch mismatches with the server.
    const python = process.env.PYTHON || (process.platform === 'win32' ? 'python' : 'python3');
    const {html, ...schema} = JSON.parse(execFileSync(python, ['-B', '-X', 'utf8', '-c', [
        'import json, sys, scheduler as s, ui_i18n as i',
        'i.LANGUAGE.set(sys.argv[1])',
        'print(json.dumps(dict(html=i.asset("scheduler.html"), templates=s.TEMPLATES,',
        '    published_outputs=s.PUBLISHED_OUTPUTS, vpn_health_task_id=s.VPN_HEALTH_TASK_ID)))',
    ].join('\n'), language], {cwd: path.join(__dirname, '../vendor/panel/panel'), encoding: 'utf8'}));
    const data = {...schema, main_routes: [], balance_routes: [['LOADBALANCE', 'Shared pool']],
        scenarios: [['all', 'All'], ['blocked', 'Blocked']], connections: [],
        profile_groups: groups, profile_cards, profile_catalog: catalog(''), snapshot};
    return html.replace('</head>', () => '<style>' + read('control_shared.css') + read('panel_layout.css') +
        '</style><script>' + read('ui_catalog.js') + '\n' + read('ui_i18n.js') + '</script></head>')
        .replace('<body>', '<body><main class="unified-main panel-content">').replace('</body>', '</main></body>')
        .replace('<!-- SCHEDULER_SCRIPT -->', () => read('scheduler.js'))
        .replace('<!-- SCHEDULER_DATA -->', () => JSON.stringify(data));
}

async function checkGrid(dialog, width) {
    const grid = await dialog.evaluate(node => {
        const fields = [...node.querySelectorAll('.scheduler-profile-field')];
        const rects = fields.map(field => field.lastElementChild.getBoundingClientRect());
        const bounds = node.getBoundingClientRect();
        return {
            overflow: node.scrollWidth > node.clientWidth || rects.some(rect => rect.left < bounds.left || rect.right > bounds.right),
            heights: rects.map(rect => rect.height),
            rows: rects.slice(2, 6).map(rect => rect.bottom),
        };
    });
    assert.equal(grid.overflow, false);
    assert.equal(grid.heights.length, 11);
    assert.ok(grid.heights.every(height => height >= 40));
    assert.equal(new Set(grid.rows).size, width < 760 ? 2 : 1);
}

test('scheduler handles provider view, editing, validation, reset and inactive profiles', {skip: !chromium}, async t => {
    const channel = process.env.PLAYWRIGHT_CHROMIUM_CHANNEL || (process.platform === 'win32' ? 'chrome' : undefined);
    const browser = await chromium.launch({channel, headless: true});
    t.after(() => browser.close());
    for (const [width, language] of [[1374, 'ru'], [390, 'en']]) {
        const html = testPage(language);
        const page = await browser.newPage({viewport: {width, height: 900}});
        page.setDefaultTimeout(4000);
        await page.context().addCookies([{url: 'http://panel.test/', name: 'ui_language', value: language}]);
        const errors = [], reads = [], writes = [], runs = [];
        let current = snapshot;
        page.on('pageerror', error => errors.push(String(error)));
        await page.addInitScript(() => { window.configurationDraft = {updateStatus(result) { window.updated = result; }}; });
        await page.route('**/*', route => {
            const request = route.request(), url = new URL(request.url());
            if (url.pathname === '/api/scheduler/profile') {
                const key = url.searchParams.get('id');
                reads.push(key);
                const profile = key === id ? pool : {...other, ok: true, values: other.defaults};
                return route.fulfill({json: {...profile, groups, flow, catalog: catalog(key),
                    sources: key === id ? ['g-0'] : ['g-2'], id: key, baseline: 'rev ' + reads.length}});
            }
            if (url.pathname === '/api/actions/queue') {
                writes.push(Object.fromEntries(new URLSearchParams(request.postData())));
                if (writes.length === 1) return route.fulfill({status: 409, json: {ok: false, message: 'Conflict'}});
                return route.fulfill({json: {ok: true, revision: 3, pending: true, sections: ['balancers']}});
            }
            if (url.pathname === '/api/scheduler') {
                if (request.method() === 'GET') return route.fulfill({json: current});
                const payload = request.postDataJSON();
                runs.push(payload);
                if (payload.action === 'save') {
                    const results = {'s-0-1': {success: true, time_ms: 52}};
                    current = {...snapshot, tasks: {...snapshot.tasks, user: payload.task},
                        published_steps: {user: {s1: results}}, latest: {user: {steps: [
                            {step: 's1', output: {success: true, successful_count: 1, failed_count: 0, results}},
                            {step: 's2', output: {success: true, selected_count: 1, selected: ['s-0-1']}},
                        ]}}};
                }
                return route.fulfill({json: {snapshot: current}});
            }
            if (url.pathname === '/') return route.fulfill({contentType: 'text/html; charset=utf-8', body: html});
            return route.abort();
        });
        const dialog = page.locator('#scheduler-dialog');
        const go = query => page.goto('http://panel.test/?tab=scheduler&' + query);
        await go('view_task=' + id);
        await dialog.locator('.scheduler-step').last().waitFor();
        assert.equal(await dialog.locator('.scheduler-step input:visible,.scheduler-step select:visible').count(), 0);
        assert.equal(await dialog.locator('.scheduler-step[open]').count(), 2);
        assert.ok((await dialog.locator('h3').textContent()).endsWith(name));
        assert.ok((await dialog.innerText()).includes(group));
        assert.ok((await dialog.innerText()).includes(language === 'ru' ? 'Отбор серверов' : 'Server selection'));
        assert.equal(await dialog.locator('.scheduler-profile-sublist[open]').count(), 0);
        assert.ok((await dialog.innerText()).includes(pool.host));
        assert.ok((await dialog.innerText()).includes(language === 'ru' ? 'Допустимая доля ошибок, %' : 'Allowed failure rate, %'));
        assert.ok(!(await dialog.innerText()).includes(members.at(-1)));
        await checkGrid(dialog, width);
        await dialog.locator('#scheduler-profile-run').click();
        await dialog.locator('#scheduler-profile-edit').click();
        const field = key => dialog.locator('[name="' + key + '"]:visible');
        await field('address').waitFor();
        assert.deepEqual(runs, [{action: 'run', id}]);
        assert.deepEqual(reads, [id, id]);
        assert.equal(await field('address').inputValue(), '');
        assert.equal(await field('address').getAttribute('placeholder'), pool.host);
        assert.equal(await dialog.locator('#scheduler-help:visible,#scheduler-add-step:visible').count(), 0);
        assert.equal(await dialog.locator('.scheduler-destination').count(), 2);
        assert.equal(await dialog.locator('.scheduler-destination').last().isDisabled(), true);
        assert.equal(await dialog.locator('.scheduler-step-actions button').count(), 1);
        assert.equal(await dialog.locator('#scheduler-profile-links').count(), 0);
        const picker = dialog.locator('[data-sources]');
        const trigger = picker.locator('.scheduler-picker-trigger');
        const chips = picker.locator('.scheduler-picker-chip');
        const open = async () => picker.locator('.scheduler-picker-control').click({position: {x: 2, y: 8}});
        const option = key => picker.locator('input[value="' + key + '"]');
        const costs = dialog.locator('.scheduler-profile-cost');
        const choose = async key => { await open(); await option(key).click(); };
        assert.equal(await chips.count(), 1);
        assert.equal(await field('parallel').inputValue(), '4');
        await checkGrid(dialog, width);
        await field('interval').fill('45.5');
        await dialog.locator('.scheduler-profile-sublist summary').last().click();
        await open();
        assert.equal(await picker.locator('.scheduler-options').first().locator('input').count(), 4);
        assert.equal(await option('s-0-1').isDisabled(), true);
        assert.equal(await option('g-2').isEnabled(), true);
        await option('g-2').click();
        assert.equal(await chips.count(), 2);
        assert.equal(await dialog.locator('.scheduler-profile-sublist[open]').count(), 1);
        assert.equal(await costs.count(), members.length + 2);
        await dialog.locator('.scheduler-profile-sublist summary').last().click();
        assert.equal(await field('interval').inputValue(), '45.5');
        assert.equal(await field('address').inputValue(), 'https://public.test/ping');
        assert.ok((await costs.last().textContent()).includes(other.name));
        await choose('g-all');
        assert.equal(await costs.count(), members.length + 3);
        await chips.last().locator('button').click();
        assert.equal(await costs.count(), members.length + 2);
        await chips.last().locator('button').click();
        assert.equal(await costs.count(), members.length);
        await trigger.press('Enter');
        const search = picker.locator('input[type="search"]');
        await search.fill('France');
        await search.press('Enter');
        assert.equal(await chips.count(), 2);
        assert.equal(await costs.count(), members.length + 1);
        assert.equal(await costs.last().textContent(), 'France');
        await field('fallback').selectOption('s-standalone');
        await chips.last().locator('button').click();
        assert.equal(await field('fallback').locator('option[value="s-standalone"]').count(), 0);
        assert.equal(await costs.count(), members.length);
        await chips.first().locator('button').click();
        assert.equal(await chips.count(), 0);
        assert.equal(await costs.count(), 0);
        await dialog.locator('#scheduler-save').click();
        assert.equal(writes.length, 0);
        await choose('g-1');
        assert.equal(await field('interval').inputValue(), '35');
        assert.equal(await field('address').inputValue(), alternative.defaults.address);
        assert.equal(await field('fallback').inputValue(), 'east');
        await chips.first().locator('button').click();
        await choose('g-0');
        assert.equal(await field('interval').inputValue(), '45.5');
        assert.equal(await costs.count(), members.length);
        await field('address').fill('');
        await field('parallel').fill('2');
        await dialog.locator('.scheduler-step-actions button').click();
        await dialog.locator('.scheduler-condition select').nth(1).selectOption('failed_count');
        await dialog.locator('.scheduler-condition select').nth(2).selectOption('ge');
        await dialog.locator('.scheduler-condition input').fill('3');
        await dialog.locator('.scheduler-condition .scheduler-destination').selectOption('rank');
        await dialog.locator('.scheduler-step').first().locator('.scheduler-destination').last().selectOption('');
        await field('mode').selectOption('simple');
        await field('fallback').selectOption('backup');
        await field('baselines').fill('5, 0');
        await dialog.locator('#scheduler-save').click();
        assert.equal(writes.length, 0);
        await field('baselines').fill('5, 17.5');
        await dialog.locator('.scheduler-profile-sublist summary').last().click();
        await dialog.locator('.scheduler-profile-cost input').nth(1).fill('1.2');
        await dialog.locator('#scheduler-save').click();
        await dialog.locator('#scheduler-editor-error').waitFor();
        assert.equal(await dialog.locator('#scheduler-editor-error').textContent(), 'Conflict');
        assert.equal(await field('interval').inputValue(), '45.5');
        await dialog.locator('#scheduler-save').click();
        await dialog.waitFor({state: 'hidden'});
        const {payload, flow: savedFlow, sources, ...metadata} = writes[1];
        assert.deepEqual(JSON.parse(sources), ['g-0']);
        assert.deepEqual(JSON.parse(savedFlow), [{id: 'probe', next: '', conditions: [
            {output: 'failed_count', op: 'ge', value: 3, next: 'rank'}]}, flow[1]]);
        assert.deepEqual(metadata, {action: 'profile_pool_settings', id, group, baseline: 'rev 2'});
        assert.deepEqual(JSON.parse(payload), {...values, interval: 45.5, mode: 'simple', parallel: 2, fallback: 'backup',
            baselines: [5, 17.5], costs: {...values.costs, LOADBALANCE: 1.2}});
        assert.equal(await page.evaluate(() => window.updated.revision), 3);
        await page.locator('.scheduler-actions').first().locator('button').nth(1).click();
        await dialog.locator('#scheduler-profile-reset').click();
        await dialog.waitFor({state: 'hidden'});
        assert.deepEqual(writes.at(-1), {action: 'profile_pool_settings', id, group, baseline: 'rev 3', reset: '1'});
        const rows = page.locator('.scheduler-task');
        assert.equal(await rows.count(), 2);
        const inactive = rows.filter({hasText: other.name});
        assert.ok((await inactive.innerText()).includes(language === 'ru' ? 'Профиль неактивен' : 'Inactive profile'));
        assert.ok(await inactive.locator('button').last().isDisabled());
        await inactive.locator('button').first().click();
        await dialog.locator('.scheduler-step').last().waitFor();
        assert.ok(await dialog.locator('#scheduler-profile-run').isDisabled());
        await dialog.locator('#scheduler-profile-edit').click();
        await field('address').waitFor();
        assert.equal(reads.at(-1), other.id);
        assert.equal(writes.length, 3);
        assert.equal(await field('address').inputValue(), other.defaults.address);
        await choose('s-standalone');
        await dialog.locator('#scheduler-save').click();
        await dialog.waitFor({state: 'hidden'});
        assert.deepEqual(JSON.parse(writes.at(-1).sources), ['g-2', 's-standalone']);
        assert.equal(writes.at(-1).id, other.id);
        assert.equal(writes.at(-1).group, other.group);
        await page.locator('#scheduler-add').click();
        const cards = dialog.locator('.scheduler-step');
        await field('name').fill('Обычная задача');
        await cards.first().locator('select').first().selectOption('profile_probe');
        await choose('g-0');
        await dialog.locator('#scheduler-add-step').click();
        await cards.last().locator('select').first().selectOption('profile_rank');
        assert.equal(await field('probe_step').inputValue(), 's1');
        assert.equal(await field('address').inputValue(), '');
        await choose('s-standalone');
        assert.equal(await costs.count(), members.length + 1);
        await choose('g-2');
        assert.equal(await costs.count(), members.length + 3);
        await chips.last().locator('button').click();
        assert.equal(await costs.count(), members.length + 1);
        await cards.last().locator('.scheduler-step-actions button').first().click();
        await cards.last().locator('.scheduler-condition select').nth(1).selectOption('selected_count');
        await cards.last().locator('.scheduler-condition input').fill('2');
        await dialog.locator('#scheduler-add-step').click();
        await cards.last().locator('.scheduler-step-actions button').last().click();
        assert.equal(await cards.count(), 2);
        await dialog.locator('#scheduler-save').click();
        await dialog.waitFor({state: 'hidden'});
        const saved = runs.at(-1);
        assert.equal(saved.action, 'save');
        const [probe, rank] = saved.task.steps;
        assert.equal(probe.template, 'profile_probe');
        assert.equal(probe.inputs.profile, '');
        assert.equal(probe.inputs.group, '');
        assert.deepEqual(probe.inputs.sources, ['g-0', 's-standalone']);
        assert.equal(probe.inputs.address, 'https://public.test/ping');
        assert.equal(rank.template, 'profile_rank');
        assert.equal(rank.inputs.probe_step, probe.id);
        assert.equal(rank.conditions[0].output, 'selected_count');
        const user = page.locator('.scheduler-task').filter({hasText: 'Обычная задача'});
        const output = 'Подписка · ' + name + ' · LOADBALANCE';
        assert.equal(await user.locator('.scheduler-outcomes li > span:first-child').first().textContent(), output);
        assert.equal(await user.locator('.scheduler-outcomes li > span:first-child').last().textContent(), output);
        assert.ok((await user.innerText()).includes(output));
        assert.ok(!(await user.innerText()).includes('selected_count'));
        await page.locator('.scheduler-actions').first().locator('button').nth(1).click();
        await cards.first().locator('.scheduler-step-actions button').first().click();
        const reference = cards.first().locator('.scheduler-condition select');
        await reference.first().selectOption('published');
        await reference.nth(1).selectOption('user');
        await reference.nth(2).selectOption('s1');
        const available = await reference.nth(3).locator('option').allTextContents();
        assert.equal(available.length, 1 + members.length + 1);
        assert.ok(available.includes(output));
        assert.ok(available.includes('France'));
        await reference.nth(3).selectOption('s-0-1');
        assert.ok(await dialog.evaluate(node => node.scrollWidth <= node.clientWidth));
        await dialog.locator('#scheduler-cancel').click();
        assert.equal(writes.length, 4);
        const clone = page.locator('#scheduler-clone-dialog');
        const target = clone.locator('select');
        const cloneAction = rows.first().getByRole('button', {name: language === 'ru' ? 'Клонировать' : 'Clone', exact: true});
        await cloneAction.click();
        assert.ok(await clone.locator('[type=submit]').isDisabled());
        assert.equal(await target.locator('option[value="' + id + '"]').count(), 0);
        assert.equal(await target.locator('option[value="' + other.id + '"]').count(), 1);
        assert.ok(await clone.evaluate(node => node.scrollWidth <= node.clientWidth));
        await target.selectOption(other.id);
        await clone.locator('[type=submit]').click();
        await field('address').waitFor();
        assert.deepEqual(reads.slice(-2), [id, other.id]);
        assert.equal(await field('interval').inputValue(), '120');
        assert.equal(await field('address').inputValue(), other.defaults.address);
        assert.equal(await field('fallback').inputValue(), 'east');
        assert.equal(await costs.count(), 2);
        assert.equal(writes.length, 4);
        await dialog.locator('#scheduler-save').click();
        await dialog.waitFor({state: 'hidden'});
        const transfer = writes.at(-1);
        assert.equal(transfer.id, other.id);
        assert.equal(transfer.group, other.group);
        assert.equal(transfer.baseline, 'rev ' + reads.length);
        assert.deepEqual(JSON.parse(transfer.sources), ['g-2']);
        assert.deepEqual(JSON.parse(transfer.payload), {...values, fallback: 'east', address: other.defaults.address, costs: {}});
        assert.deepEqual(JSON.parse(transfer.flow), flow);
        await cloneAction.click();
        await target.selectOption('scenario:blocked');
        await clone.locator('[type=submit]').click();
        await field('name').waitFor();
        assert.equal(await field('enabled').isChecked(), false);
        assert.equal(await field('interval').inputValue(), '120');
        assert.equal(await field('fallback').inputValue(), 's-0-1');
        await field('name').fill('Scenario copy');
        await dialog.locator('#scheduler-save').click();
        await dialog.waitFor({state: 'hidden'});
        const copied = runs.at(-1);
        assert.equal(copied.id, null);
        assert.equal(copied.task.owner_scenario, 'blocked');
        assert.equal(copied.task.enabled, false);
        assert.deepEqual(copied.task.steps[0].inputs.sources, ['g-0']);
        assert.deepEqual(copied.task.steps[1].inputs.costs, {'s-0-0': 1.5});
        assert.equal(copied.task.steps[1].inputs.probe_step, 'probe');
        assert.equal(copied.task.steps[0].next, 'rank');
        assert.ok(!('profile_pool' in copied.task));
        await rows.filter({hasText: 'Scenario copy'}).getByRole('button', {
            name: language === 'ru' ? 'Клонировать' : 'Clone', exact: true,
        }).click();
        await target.selectOption('scenario:all');
        await clone.locator('[type=submit]').click();
        await field('name').waitFor();
        assert.match(await field('name').inputValue(), /^(Копия|Copy) · Scenario copy$/);
        await dialog.locator('#scheduler-save').click();
        await dialog.waitFor({state: 'hidden'});
        assert.equal(runs.at(-1).id, null);
        assert.equal(runs.at(-1).task.owner_scenario, 'all');
        assert.equal(copied.task.owner_scenario, 'blocked');
        assert.equal(writes.length, 5);
        await cloneAction.click();
        await target.selectOption('check:g-all');
        await clone.locator('[type=submit]').click();
        await field('name').waitFor();
        await dialog.locator('#scheduler-save').click();
        await dialog.waitFor({state: 'hidden'});
        const check = runs.at(-1);
        assert.equal(check.id, null);
        assert.equal(check.task.enabled, false);
        assert.deepEqual(check.task.steps[0].inputs.sources, ['g-all']);
        assert.equal(check.task.steps[0].inputs.address, 'https://public.test/ping');
        assert.equal(check.task.steps[1].inputs.fallback, '');
        assert.deepEqual(check.task.steps[1].inputs.costs, {});
        assert.equal(writes.length, 5);
        assert.deepEqual(errors, []);
        await page.close();
    }
});
