const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const html = fs.readFileSync(path.join(__dirname, '../vendor/panel/panel/components_ui.html'), 'utf8');
const source = html.match(/<script>([\s\S]+?)<\/script>/)[1];
const flush = () => new Promise(resolve => setImmediate(resolve));
const check = (id, status) => ({id, status, message: 'test'});
const catalog = (job = null) => ({check: job, architecture: 'arm64', checked_at: 'test', items: {}, errors: {}});

function harness(responses) {
    const calls = [], timers = new Map(), events = new EventTarget();
    const button = {disabled: true}, status = {}, note = {};
    const system = {dataset: {systemComponent: 'musl'}, querySelector: key => key === '.component-version-note' ? note : null};
    const document = {
        getElementById: id => id === 'component-check-all' ? button : status,
        querySelectorAll: key => key === '[data-system-component]' ? [system] : [],
    };
    async function fetch(url, {method, signal}) {
        calls.push(method);
        const item = responses.shift();
        if (item === 'hang') return new Promise((_, reject) => signal.addEventListener('abort', () => reject(signal.reason)));
        if (item instanceof Error) throw item;
        return {ok: true, json: async () => item};
    }
    events.uiText = value => value;
    vm.runInNewContext(source, {
        document, window: events, Event, AbortController, fetch,
        setTimeout(callback, delay) { timers.set(callback, delay); return callback; },
        clearTimeout: callback => timers.delete(callback),
    });
    async function tick(delay) {
        const callback = [...timers.keys()].find(fn => timers.get(fn) === delay);
        assert.ok(callback, 'Expected a timer of ' + delay + ' ms');
        timers.delete(callback);
        callback();
        await flush();
    }
    function send(detail) {
        events.dispatchEvent(Object.assign(new Event('component-catalog-status'), {detail}));
    }
    return {calls, button, status, timers, tick, send, events, note};
}

test('a hanging first read times out, retries twice and leaves the check button usable', async () => {
    const ui = harness(['hang', new Error(), new Error()]);
    await ui.tick(6000);
    await ui.tick(500);
    await ui.tick(1500);
    assert.deepEqual(ui.calls, ['GET','GET','GET']);
    assert.equal(ui.button.disabled, false);
    assert.equal(ui.timers.size, 0);
});

test('a lost submit response is reconciled with GET, never another POST', async () => {
    const ui = harness([catalog(), 'hang', catalog(check(7,'running')), new Error(), catalog(check(7,'done'))]);
    await flush();
    const submit = ui.button.onclick();
    await ui.button.onclick();
    await ui.tick(6000);
    await submit;
    assert.equal(ui.button.disabled, true);
    ui.send(check(7,'done'));
    await flush();
    ui.send(check(7,'running'));
    await ui.tick(500);
    assert.deepEqual(ui.calls, ['GET','POST','GET','GET','GET']);
    assert.match(ui.status.textContent, /arm64/);
    assert.equal(ui.button.disabled, false);
    assert.equal(ui.timers.size, 0);
});

test('missing queue events trigger a final bounded read without permanent polling', async () => {
    const running = check(3,'running');
    const ui = harness([catalog(), {job_id: 3}, catalog(running), catalog(check(3,'done'))]);
    await flush();
    await ui.button.onclick();
    ui.send(running);
    await ui.tick(45000);
    ui.send(running);
    assert.equal(ui.button.disabled, false);
    assert.equal(ui.timers.size, 0);
    ui.send(check(3,'done'));
    await flush();
    assert.match(ui.status.textContent, /arm64/);
    assert.deepEqual(ui.calls, ['GET','POST','GET','GET']);
});

test('new rows reload component metadata, showing Alpine errors and the last successful date', async () => {
    const ui = harness([catalog(), {...catalog(), errors: {alpine:"Command ['apk', 'list'] timed out"}, stale: {musl:'2026-02-01'}}]);
    await flush();
    ui.events.dispatchEvent(new Event('component-rows-updated'));
    await flush();
    assert.match(ui.status.textContent, /Alpine.*из кеша от 2026-02-01/);
    assert.doesNotMatch(ui.status.textContent, /Command|timed out/);
    assert.equal(ui.note.hidden, true);
});

test('a delayed running response cannot overwrite a completed check', async () => {
    const ui = harness(['hang', catalog(check(42,'done'))]);
    ui.send(check(42,'done'));
    await flush();
    ui.send(check(42,'running'));
    ui.send(check(41,'failed'));
    assert.equal(ui.button.disabled, false);
    assert.equal(ui.timers.size, 0);
    assert.match(ui.status.textContent, /arm64/);
});
