// Run with node --test tests/scheduler_profile_ui.test.cjs and Playwright installed.
// No panel, VPN endpoints or router are contacted. All requests are intercepted.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
let chromium;
try { ({chromium} = require('playwright')); }
catch (error) { if (error.code !== 'MODULE_NOT_FOUND') throw error; }

const read = name => fs.readFileSync(path.join(__dirname, '../vendor/panel/panel', name), 'utf8');
const id = 'pool-profile-abc-plan';
const name = 'Авто-выбор · Включено';
const members = ['Отключено', 'LOADBALANCE', '🇸🇪 SWE, 3', 'V'.repeat(160)];
const values = {interval: 120, timeout_ms: 5000, sampling: 10, mode: 'burst', expected: 2,
    max_rtt_ms: 300, tolerance: 15, baselines: [10, 25.5], costs: {Отключено: 1.5},
    fallback: 'LOADBALANCE', address: ''};
const group = 'auto & ' + 'Группа'.repeat(16);
const pool = {id, group, name, ok: true, host: 'probe.example', members, baseline: 'rev 1', custom: true,
    pending: true, values, defaults: {...values, fallback: 'backup'}};
const task = {name, interval: 120, enabled: true, profile_pool: true, profile_tags: members,
    steps: [{template: 'profile_probe', id: 'probe'}, {template: 'profile_rank', id: 'rank'}]};
const snapshot = {tasks: {[id]: task}, latest: {}, manual: [], profile_running: []};
const data = {templates: {profile_probe: {name: 'Проверка серверов профиля', managed: true},
    profile_rank: {name: 'Отбор серверов профиля', managed: true}},
    main_routes: [], balance_routes: [], scenarios: [], connections: [], snapshot};
const html = read('scheduler.html')
    .replace('</head>', () => '<style>' + read('control_shared.css') + read('panel_layout.css') +
        '</style><script>' + read('ui_catalog.js') + '\n' + read('ui_i18n.js') + '</script></head>')
    .replace('<body>', '<body><main class="unified-main panel-content">').replace('</body>', '</main></body>')
    .replace('<!-- SCHEDULER_SCRIPT -->', () => read('scheduler.js'))
    .replace('<!-- SCHEDULER_DATA -->', () => JSON.stringify(data));

async function checkGrid(dialog, width) {
    const grid = await dialog.evaluate(node => {
        const fields = [...node.querySelectorAll('.scheduler-profile-field')];
        const rects = fields.map(field => field.lastElementChild.getBoundingClientRect());
        const bounds = node.getBoundingClientRect();
        return {
            overflow: node.scrollWidth > node.clientWidth || rects.some(rect => rect.left < bounds.left || rect.right > bounds.right),
            heights: rects.map(rect => rect.height),
            rows: rects.slice(1, 5).map(rect => rect.y),
        };
    });
    assert.equal(grid.overflow, false);
    assert.equal(grid.heights.length, 10);
    assert.ok(grid.heights.every(height => height >= 40));
    assert.equal(new Set(grid.rows).size, width < 760 ? 2 : 1);
}

test('scheduler handles provider view, editing, validation, reset and inactive profiles', {skip: !chromium}, async t => {
    const channel = process.env.PLAYWRIGHT_CHROMIUM_CHANNEL || (process.platform === 'win32' ? 'chrome' : undefined);
    const browser = await chromium.launch({channel, headless: true});
    t.after(() => browser.close());
    for (const width of [1374, 390]) {
        const page = await browser.newPage({viewport: {width, height: 900}});
        page.setDefaultTimeout(4000);
        const errors = [], reads = [], writes = [], runs = [];
        page.on('pageerror', error => errors.push(String(error)));
        await page.addInitScript(() => { window.configurationDraft = {updateStatus(result) { window.updated = result; }}; });
        await page.route('**/*', route => {
            const request = route.request(), url = new URL(request.url());
            if (url.pathname === '/api/scheduler/profile') {
                const key = url.searchParams.get('id');
                reads.push(key);
                return route.fulfill({json: {...pool, id: key, baseline: 'rev ' + reads.length}});
            }
            if (url.pathname === '/api/actions/queue') {
                writes.push(Object.fromEntries(new URLSearchParams(request.postData())));
                if (writes.length === 1) return route.fulfill({status: 409, json: {ok: false, message: 'Conflict'}});
                return route.fulfill({json: {ok: true, revision: 3, pending: true, sections: ['balancers']}});
            }
            if (url.pathname === '/api/scheduler') {
                if (request.method() === 'GET') return route.fulfill({json: snapshot});
                runs.push(request.postDataJSON());
                return route.fulfill({json: {snapshot}});
            }
            if (url.pathname === '/') return route.fulfill({contentType: 'text/html; charset=utf-8', body: html});
            return route.abort();
        });
        const dialog = page.locator('#scheduler-dialog');
        const go = query => page.goto('http://panel.test/?tab=scheduler&' + query);
        await go('view_task=' + id);
        await dialog.locator('.scheduler-step').last().waitFor();
        assert.equal(await dialog.locator('input:visible,select:visible').count(), 0);
        assert.equal(await dialog.locator('.scheduler-step[open]').count(), 2);
        assert.ok((await dialog.locator('h3').textContent()).endsWith(name));
        assert.ok((await dialog.locator('.scheduler-profile-sublist summary').first().textContent()).includes(group));
        assert.equal(await dialog.locator('.scheduler-profile-sublist[open]').count(), 0);
        assert.ok((await dialog.innerText()).includes(pool.host));
        assert.ok((await dialog.innerText()).includes('Allowed failure rate, %'));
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
        assert.equal(await dialog.locator('#scheduler-help:visible,#scheduler-add-step:visible,.scheduler-destination').count(), 0);
        await checkGrid(dialog, width);
        await field('interval').fill('45.5');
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
        const {payload, ...metadata} = writes[1];
        assert.deepEqual(metadata, {action: 'profile_pool_settings', id, group, baseline: 'rev 2'});
        assert.deepEqual(JSON.parse(payload), {...values, interval: 45.5, mode: 'simple', fallback: 'backup',
            baselines: [5, 17.5], costs: {...values.costs, LOADBALANCE: 1.2}});
        assert.equal(await page.evaluate(() => window.updated.revision), 3);
        await page.locator('.scheduler-actions button').first().click();
        await dialog.locator('#scheduler-profile-reset').click();
        await dialog.waitFor({state: 'hidden'});
        assert.deepEqual(writes.at(-1), {action: 'profile_pool_settings', id, group, baseline: 'rev 3', reset: '1'});
        await go('edit=' + id + '-disabled');
        await field('address').waitFor();
        assert.equal(reads.at(-1), id + '-disabled');
        assert.equal(writes.length, 3);
        assert.deepEqual(errors, []);
        await page.close();
    }
});
