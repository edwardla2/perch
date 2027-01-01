import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createUsage, formatDuration, siteOf, visibleSites } from '../src/usage.js';

const SECOND = 1000, MINUTE = 60_000, DAY = 86_400_000;
function fixture(saved) {
  const data = new Map(saved === undefined ? [] : [['perch-usage-v1', saved]]);
  const storage = { getItem: k => data.get(k) ?? null, setItem: (k, v) => data.set(k, v) };
  const clock = { at: new Date(2027, 0, 1, 12).getTime() };
  const open = () => createUsage({ storage, now: () => clock.at });
  return { data, clock, open, usage: open() };
}
const run = (f, sites, ms) => { f.usage.track(sites); for (let t = 0; t < ms; t += 5 * SECOND) { f.clock.at += 5 * SECOND; f.usage.track(sites); } };

test('only web addresses are sites, without path or www', () => {
  assert.equal(siteOf('https://www.github.com/a?b=secret'), 'github.com');
  for (const url of ['', 'about:blank', 'tauri://localhost/index.html', undefined]) assert.equal(siteOf(url), null);
});
test('counts only visible panes, and a site open in both once', () => {
  const tabs = [{id:'a',url:'https://x.com/1'},{id:'b',url:'https://x.com/2'},{id:'c',url:'https://y.com'}];
  assert.deepEqual(visibleSites({left:'a',right:null,tabs}), ['x.com']);
  assert.deepEqual(visibleSites({left:'a',right:'b',tabs}), ['x.com']);
  assert.deepEqual(visibleSites({left:'a',right:'c',tabs}), ['x.com','y.com']);
});
test('split view counts both sites but the clock once', () => {
  const f = fixture(); run(f, ['x.com','y.com'], MINUTE);
  assert.deepEqual(f.usage.summary(1), { total: MINUTE, sites: [['x.com', MINUTE],['y.com', MINUTE]] });
});
test('hidden time and blank tabs are not counted', () => {
  const f = fixture(); run(f, ['x.com'], MINUTE);
  f.usage.track([]); f.clock.at += 30 * MINUTE; run(f, ['y.com'], 2 * MINUTE);
  assert.deepEqual(f.usage.summary(1), { total: 3 * MINUTE, sites: [['y.com', 2 * MINUTE],['x.com', MINUTE]] });
});
test('a long gap such as sleep is capped, and a clock set back adds nothing', () => {
  const f = fixture(); f.usage.track(['x.com']); f.clock.at += 8 * 60 * MINUTE; f.usage.track(['x.com']);
  assert.equal(f.usage.summary(1).total, MINUTE);
  f.clock.at -= MINUTE; f.usage.track(['x.com']);
  assert.equal(f.usage.summary(1).total, MINUTE);
});
test('survives a restart and separates today from the week', () => {
  const f = fixture(); run(f, ['x.com'], MINUTE);
  f.clock.at += DAY; f.usage = f.open(); run(f, ['x.com'], 2 * MINUTE);
  assert.equal(f.usage.summary(1).total, 2 * MINUTE); assert.equal(f.usage.summary(7).total, 3 * MINUTE);
  f.clock.at += 7 * DAY; assert.equal(f.usage.summary(7).total, 0);
});
test('keeps 30 days', () => {
  const f = fixture(); for (let i = 0; i < 35; i++) { run(f, ['x.com'], MINUTE); f.usage.track([]); f.clock.at += DAY; }
  assert.equal(Object.keys(JSON.parse(f.data.get('perch-usage-v1'))).length, 30);
});
test('clear forgets everything, including what is stored', () => {
  const f = fixture(); run(f, ['x.com'], MINUTE); f.usage.clear();
  assert.equal(f.usage.summary(30).total, 0); assert.equal(f.data.get('perch-usage-v1'), '{}');
});
test('unreadable or missing storage starts empty and still counts', () => {
  for (const bad of ['{', 'null', '[1]', '{"2027-01-01":null}', '{"2027-01-01":{"total":"x","sites":{}}}']) {
    const f = fixture(bad); run(f, ['x.com'], MINUTE); assert.equal(f.usage.summary(1).total, MINUTE);
  }
  const broken = createUsage({ storage: undefined }); broken.track(['x.com']); broken.track([]);
});
test('formats durations', () => {
  assert.deepEqual([0, 5 * SECOND, MINUTE, 59.9 * MINUTE, 60 * MINUTE, 125 * MINUTE].map(formatDuration), ['0m','<1m','1m','59m','1h 0m','2h 5m']);
});
