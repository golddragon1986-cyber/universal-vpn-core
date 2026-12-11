const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = name => fs.readFileSync(path.join(__dirname, '../vendor/panel/panel', name), 'utf8');
const queue = [...read('action_queue_ui.html').matchAll(/<script>([\s\S]+?)<\/script>/g)]
    .find(match => match[1].includes('/api/actions/status'))[1];
const draft = read('configuration_draft_ui.js');
const view = draft.slice(0, draft.indexOf('})();') + 5);
const flush = () => new Promise(resolve => setImmediate(resolve));
const job = (id, status = 'done') => ({id, status, created: 100, label: 'Job ' + id});
const status = (jobs, running = 0) => ({jobs, running, queued: 0, total: jobs.length});

function harness(history = {state: {other: 1}, scrollRestoration: 'auto'}) {
    const calls = [], timers = new Map(), listeners = {}, window = new EventTarget();
    window.panelEvents = Object.assign(new EventTarget(), {connected: true});
    history.replaceState = value => { history.state = structuredClone(value); };
    const element = () => Object.assign(new EventTarget(), {
        dataset: {}, toggleAttribute() {}, querySelector: () => ({}), querySelectorAll: () => [],
        replaceChildren() {}, append() {},
    });
    const document = {
        body: {dataset: {page: 'services'}}, querySelectorAll: () => [], querySelector: () => null,
        getElementById: element, createElement: element,
        addEventListener(name, fn) { (listeners[name] ??= []).push(fn); },
    };
    const ui = {
        window, document, history, calls, timers, reloads: 0, scrollY: 0, scrollX: 0, innerHeight: 600,
        location: {reload() { ui.reloads++; }}, CSS: {escape: String},
        requestAnimationFrame: fn => fn(), ResizeObserver: class { observe() {} disconnect() {} },
        Event, CustomEvent, URLSearchParams, AbortSignal,
        FormData: class { constructor(form) { return new URLSearchParams(form.fields); } },
        setTimeout(fn, delay) { timers.set(fn, delay); return fn; }, clearTimeout: fn => timers.delete(fn),
        async fetch(url) {
            calls.push(url);
            if (url === '/api/actions/queue') return {ok: true, json: async () => ({ok: true, job_id: ui.id})};
            if (url === '/api/actions/status') return {ok: true, json: async () => ui.snapshot};
            if (url.startsWith('/api/actions/history?')) return {ok: !!ui.older, json: async () => ui.older};
            throw Error(url);
        },
        async fire(name, event) {
            for (const fn of listeners[name] || []) await fn(event);
            await flush();
        },
        async submit(id, snapshot) {
            ui.id = id;
            ui.snapshot = snapshot;
            const target = {...element(), method: 'post', closest: () => null, querySelector: () => null,
                fields: {action: 'service_toggle'}};
            await ui.fire('submit', {target, preventDefault() {}});
        },
        async push(snapshot) {
            ui.snapshot = snapshot;
            window.panelEvents.dispatchEvent(new CustomEvent('queue', {detail: snapshot}));
            await flush();
        },
    };
    window.scrollTo = ({top, left}) => { ui.scrollY = top; ui.scrollX = left; };
    vm.runInNewContext(view, ui);
    vm.runInNewContext(queue, ui);
    return ui;
}

test('reload restores disclosure state and the visible row even after the list grows', async () => {
    const first = harness();
    first.scrollY = 500;
    first.scrollX = 7;
    const details = (count, open) => ({open, className: 'clients', dataset: {}, closest: () => null,
        querySelector: () => ({textContent: 'Clients (' + count + ')'})});
    const row = {hasAttribute: attr => attr === 'data-component', getAttribute: () => 'core',
        getBoundingClientRect: () => ({top: 30, height: 45})};
    first.document.querySelectorAll = selector => selector === 'details' ? [details(2, true)] :
        selector.includes('[data-component]') ? [row] : [];
    first.window.reloadPanelView();
    assert.equal(first.reloads, 1);
    assert.equal(first.history.scrollRestoration, 'manual');

    const next = harness(first.history);
    const section = details(3, false);
    next.document.querySelectorAll = selector => selector === 'details' ? [section] : [];
    next.document.querySelector = selector => selector === '[data-component="core"]' ?
        {getClientRects: () => [1], getBoundingClientRect: () => ({top: 630 - next.scrollY})} : null;
    await next.fire('DOMContentLoaded');
    assert.equal(section.open, true);
    assert.deepEqual([next.scrollX, next.scrollY], [7, 600]);
    assert.deepEqual(next.history.state, {other: 1});
    assert.equal(next.history.scrollRestoration, 'auto');
});

test('one refresh after both jobs finish, deferred while an editor is open', async () => {
    const ui = harness();
    await ui.submit(1, status([job(1, 'running')], 1));
    await ui.submit(2, status([job(2, 'running'), job(1)], 1));
    assert.equal(ui.reloads, 0);
    ui.document.querySelector = selector => selector === 'dialog[open]' ? {} : null;
    await ui.push(status([job(2), job(1)]));
    assert.equal(ui.reloads, 0);
    ui.document.querySelector = () => null;
    await ui.fire('close');
    await ui.push(status([job(2), job(1)]));
    assert.equal(ui.reloads, 1);
    assert.equal(ui.calls.filter(url => url === '/api/actions/queue').length, 2);
});

test('a job outside the latest 30 is recovered from history after a transient failure', async () => {
    const ui = harness();
    await ui.submit(4, status([job(4, 'running')], 1));
    await ui.push(status(Array.from({length: 30}, (_, i) => job(40 - i))));
    assert.equal(ui.reloads, 0);
    assert.equal(ui.calls.at(-1), '/api/actions/history?before=5');
    ui.older = status([job(4)]);
    const retry = [...ui.timers.keys()].find(fn => ui.timers.get(fn) === 1500);
    assert.ok(retry, 'expected a status retry even with SSE connected');
    await retry();
    assert.equal(ui.reloads, 1);
    assert.equal(ui.calls.filter(url => url === '/api/actions/history?before=5').length, 2);
    assert.equal(ui.calls.filter(url => url === '/api/actions/queue').length, 1);
});
