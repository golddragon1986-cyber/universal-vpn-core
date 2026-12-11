const test = require('node:test');
const assert = require('node:assert/strict');
const {execFileSync} = require('node:child_process');
let chromium;
try { ({chromium} = require('playwright')); }
catch (error) { if (error.code !== 'MODULE_NOT_FOUND') throw error; }

function fixture() {
    const python = process.env.PYTHON || (process.platform === 'win32' ? 'python' : 'python3');
    return JSON.parse(execFileSync(python, ['-B', '-X', 'utf8', '-c', `
import json
from copy import deepcopy
from test_balancer_pools import sample, patch, scheduler, lb, ui_i18n
ui_i18n.LANGUAGE.set("ru")
db = sample()
for proxy in db["nodes"][0]["provider_profile"]["proxies"].values():
    proxy["type"] = "vless"
other = deepcopy(db["nodes"][0])
other.update(source_label="Inactive", provider_profile_key="other", proxy={"name": "profile-idle"})
db["nodes"].append(other)
db["subscriptions"]["sub"]["provider_profiles"].append({"route": "profile-idle"})
with patch.object(lb.manager, "read", return_value=db), patch.dict(scheduler.SCHEDULER.profile_tasks,
        {"pool-profile-auto": ({"name": "Active", "profile_pool": True, "steps": []}, None)}):
    states = {key: lb.profile_settings(key) for key in ("pool-profile-auto", "pool-profile-idle")}
    print(json.dumps({"html": lb.render(db=db), "states": states}))
`], {cwd: __dirname, encoding: 'utf8'}));
}

test('active and idle subscription pools share a single editor without leaving Balancers', {skip: !chromium}, async t => {
    const {html, states} = fixture();
    const channel = process.env.PLAYWRIGHT_CHROMIUM_CHANNEL || (process.platform === 'win32' ? 'chrome' : undefined);
    const browser = await chromium.launch({channel, headless: true});
    t.after(() => browser.close());
    const page = await browser.newPage({viewport: {width: 1280, height: 720}});
    page.setDefaultTimeout(4000);
    const errors = [], writes = [], loads = [];
    const url = 'http://panel.test/?tab=balancers';
    page.on('pageerror', error => errors.push(String(error)));
    await page.route('**/*', route => {
        const request = route.request(), target = new URL(request.url());
        if (target.pathname === '/api/balancers/selection') return route.fulfill({json: {}});
        if (target.pathname === '/api/scheduler/profile') {
            return route.fulfill({json: states[target.searchParams.get('id')]});
        }
        if (target.pathname === '/api/actions/queue') {
            const body = Object.fromEntries(new URLSearchParams(request.postData()));
            writes.push(body);
            states[body.id].pending = true;
            return route.fulfill({json: {ok: true, revision: 1, pending: true}});
        }
        loads.push(request.url());
        return route.fulfill({contentType: 'text/html; charset=utf-8',
            body: '<!DOCTYPE html><body style="padding:900px 0">' + html + '</body>'});
    });
    await page.goto(url);
    assert.equal(await page.locator('#scheduler-list, #scheduler-clone-dialog').count(), 0);
    assert.equal(await page.locator('#scheduler-dialog').count(), 1);
    for (const id of Object.keys(states)) {
        const row = 'balancer-members-' + id.slice(5);
        const toggle = page.locator('[aria-controls="' + row + '"]');
        await toggle.click();
        const button = page.locator('#' + row + ' .balancer-task');
        assert.equal(await button.count(), 1);
        assert.equal(await button.getAttribute('data-balancer-task'), id);
        await button.evaluate(node => node.scrollIntoView({block: 'center'}));
        const y = await page.evaluate(() => scrollY);
        await button.click();
        assert.deepEqual(errors, []);
        assert.equal(await page.locator('#scheduler-dialog').isVisible(), true);
        const interval = page.locator('#scheduler-editor input[name=interval]');
        await page.waitForFunction(() => !document.querySelector('#scheduler-save').disabled);
        await interval.fill('77');
        if (id === 'pool-profile-idle') {
            await page.locator('#scheduler-save').click();
            await page.locator('#balancer-draft-' + id).waitFor({state: 'visible'});
        } else {
            await page.locator('#scheduler-cancel').click();
        }
        await page.locator('#scheduler-dialog').waitFor({state: 'hidden'});
        assert.equal(await toggle.getAttribute('aria-expanded'), 'true');
        assert.equal(await page.evaluate(() => scrollY), y);
        assert.equal(page.url(), url);
    }
    assert.deepEqual(loads, [url]);
    assert.equal(writes.length, 1);
    assert.equal(writes[0].action, 'profile_pool_settings');
    assert.equal(writes[0].id, 'pool-profile-idle');
    assert.equal(JSON.parse(writes[0].payload).interval, 77);
    assert.deepEqual(errors, []);
});
