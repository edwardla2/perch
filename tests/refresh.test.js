import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRefreshController } from '../src/refresh.js';

function fixture(refresh, canRefresh = () => true, options = {}) {
  let next = 0;
  const jobs = new Map();
  let calls = 0;
  const controller = createRefreshController({
    refresh: async () => { calls++; return await refresh?.(); }, canRefresh,
    ...options,
    setTimer: (fn, delay) => { const id = ++next; jobs.set(id, { fn, delay }); return id; },
    clearTimer: id => jobs.delete(id),
  });
  return { controller, jobs, calls: () => calls,
    async fire() { const [id, job] = jobs.entries().next().value; jobs.delete(id); await job.fn(); },
    delay: () => jobs.values().next().value?.delay,
  };
}

test('hidden toolbar starts with no timer and ignores refresh events', () => {
  const f = fixture(); f.controller.request(); assert.equal(f.jobs.size, 0);
});
test('show refreshes immediately then polls every 1500 ms', async () => {
  const f = fixture(); f.controller.setVisible(true); assert.equal(f.delay(), 0);
  await f.fire(); assert.equal(f.calls(), 1); assert.equal(f.delay(), 1500);
});
test('hide cancels scheduled refresh', async () => {
  const f = fixture(); f.controller.setVisible(true); await f.fire();
  f.controller.setVisible(false); assert.equal(f.jobs.size, 0);
  f.controller.request(); assert.equal(f.jobs.size, 0);
});
test('bursts coalesce into one scheduled refresh', async () => {
  const f = fixture(); f.controller.setVisible(true); await f.fire();
  for (let i = 0; i < 100; i++) f.controller.request();
  assert.equal(f.jobs.size, 1); assert.equal(f.delay(), 0);
  await f.fire(); assert.equal(f.calls(), 2);
});
test('refresh waits while a user action is busy', async () => {
  let ready = false; const f = fixture(undefined, () => ready);
  f.controller.setVisible(true); await f.fire();
  assert.equal(f.calls(), 0); assert.equal(f.delay(), 1500);
  ready = true; await f.fire(); assert.equal(f.calls(), 1);
});
test('events during an in-flight refresh trigger only one follow-up', async () => {
  let finish; const f = fixture(() => new Promise(r => { finish = r; }));
  f.controller.setVisible(true); const running = f.fire();
  for (let i = 0; i < 100; i++) f.controller.request();
  assert.equal(f.jobs.size, 0); finish(); await running;
  assert.equal(f.jobs.size, 1); assert.equal(f.delay(), 0);
});
test('hiding while a refresh is in flight does not restart polling', async () => {
  let finish; const f = fixture(() => new Promise(r => { finish = r; }));
  f.controller.setVisible(true); const running = f.fire();
  f.controller.setVisible(false); finish(); await running;
  assert.equal(f.jobs.size, 0);
});


test('three unchanged snapshots back off to one poll every six seconds', async () => {
  const f = fixture(() => false, undefined, {idleInterval: 6000});
  f.controller.setVisible(true);
  await f.fire(); assert.equal(f.delay(), 1500);
  await f.fire(); assert.equal(f.delay(), 1500);
  await f.fire(); assert.equal(f.delay(), 6000);
  await f.fire(); assert.equal(f.delay(), 6000);
});
test('native event immediately wakes up idle polling', async () => {
  const f = fixture(() => false, undefined, {idleInterval: 6000});
  f.controller.setVisible(true); await f.fire(); await f.fire(); await f.fire();
  f.controller.request(); assert.equal(f.delay(), 0);
  await f.fire(); assert.equal(f.delay(), 1500);
});
test('a detected page change returns to the fast polling interval', async () => {
  let changed = false;
  const f = fixture(() => changed, undefined, {idleInterval: 6000});
  f.controller.setVisible(true); await f.fire(); await f.fire(); await f.fire();
  changed = true; await f.fire(); assert.equal(f.delay(), 1500);
});
test('hide and reshow clears idle backoff', async () => {
  const f = fixture(() => false, undefined, {idleInterval: 6000});
  f.controller.setVisible(true); await f.fire(); await f.fire(); await f.fire();
  f.controller.setVisible(false); assert.equal(f.jobs.size, 0);
  f.controller.setVisible(true); assert.equal(f.delay(), 0);
  await f.fire(); assert.equal(f.delay(), 1500);
});
