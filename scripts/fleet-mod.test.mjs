import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import test from 'node:test';

// A behavioral tree, not a native layout engine. Herdr check and shots cover GPUI.
function element() {
  const node = { kids: [], attrs: {} };
  const proxy = new Proxy(node, {
    get(target, key) {
      if (key in target) return target[key];
      return (...args) => {
        if (key === 'child') target.kids.push(args[0]);
        else if (key === 'children') target.kids.push(...args[0]);
        else if (key === 'when') { if (args[0]) args[1](proxy); }
        else {
          if (key === 'tooltip') assert.equal(target.attrs.tooltip, undefined, 'Configure each tooltip once');
          target.attrs[key] = args;
        }
        return proxy;
      };
    },
  });
  return proxy;
}

function fixture(props = {}, sharedState = new Map(), host = {}) {
  const notices = [], commands = [], executions = [], tasks = [], timers = [], urls = [], overlays = [], loops = [], closed = [], inputs = [];
  const queued = [...(host.next ?? [])];
  const handle = { focused: 0, focus() { this.focused++; } };
  const source = readFileSync(new URL('../app/mods/fleet/main.js', import.meta.url), 'utf8')
    .replace(/^import .*;\n/gm, '')
    .replace('export default class Fleet', 'globalThis.Fleet = class Fleet')
    .concat('\nglobalThis.shellWord = shellWord;\n');
  const storage = new Map(host.storage ?? []);
  const context = {
    View: class {}, div: element, svg: element, v_flex: element, h_flex: element,
    image: element, herdr: { layoutOptions: () => host.options ?? {}, window: () => host.window ?? null },
    ownProps: () => props, props: () => props, localStorage: { getItem: k => storage.get(k), setItem: (k, v) => storage.set(k, v) },
    notify: n => notices.push(n), run: (...args) => commands.push(structuredClone(args)), theme: () => host.theme ?? {},
    Input: { new: state => Object.assign(element(), { state }) },
    InputState: { new: options => {
      const state = { options, text: '', handlers: {}, released: 0, focused: 0, value: () => state.text, release: () => state.released++,
        focus: () => state.focused++, set_value: value => { state.text = value; },
        on: (event, handler) => { state.handlers[event] = handler; }, type: value => { state.text = value; state.handlers.change({}, cx); } };
      inputs.push(state);
      return state;
    } },
    closeOverlay: id => closed.push(id), keys: () => host.keys ?? [],
    layout: () => host.layout ?? null, openOverlay: o => overlays.push(structuredClone(o)),
    nextCommand: () => queued.length ? Promise.resolve(queued.shift()) : new Promise(() => {}),
    shared: k => sharedState.has(k) ? JSON.parse(JSON.stringify(sharedState.get(k))) : undefined,
    setShared: (k, v) => sharedState.set(k, JSON.parse(JSON.stringify(v))),
    home: () => '/test', spaces: () => host.spaces ?? [], panes: () => host.panes ?? [], terminals: () => host.terminals ?? [],
    exec: async (...args) => { executions.push(args); return host.exec ? host.exec(...args) : { code: 0, stdout: '', stderr: '' }; },
    readTextFile: async path => host.readTextFile?.(path) ?? null,
    knownAgents: async () => [{ key: 'claude', installed: true, run: ['/fake/claude'] }],
    appHome: () => '/test', settings: () => ({ dark: true }),
    Date: host.clock ? class extends Date { static now() { return host.clock.now; } } : Date, console,
  };
  runInNewContext(source, context);
  const app = new context.Fleet();
  const refresh = app.refresh.bind(app);
  app.refresh = () => {};
  const after = (ms, task) => {
    const timer = [ms, task];
    timers.push(timer);
    return { cancel() { const index = timers.indexOf(timer); if (index >= 0) timers.splice(index, 1); } };
  };
  const cx = { focus_handle: () => handle, spawn: task => loops.push(task), sleep: ms => new Promise(resolve => setTimeout(resolve, Math.min(ms, 1))), timer: host.timer ?? { every() {}, after }, notify() {}, stop_propagation() {}, open_url: url => urls.push(url) };
  app.init(props, cx);
  cx.spawn = task => tasks.push(task);
  const flush = async () => { while (tasks.length) await tasks.shift()(cx); };
  return { app, cx, notices, commands, executions, flush, timers, urls, refresh, overlays, loops, handle, storage, context, closed, inputs };
}

test('native space names follow Fleet, drop the former thread marker and retain custom names and tab labels', async () => {
  const spaces = [
    { id: 'chief', machine: null, named: false, name: 'exchange', tabs: [{ id: 'coordinator', named: false, name: '1' }] },
    { id: 'project', machine: null, named: true, name: 'canopy', tabs: [] },
    { id: 'worktree', machine: null, named: true, name: 'canopy/fix-login', tabs: [{ id: 'root', named: false, name: '1' }, { id: 'worker', named: false, name: '2' }] },
    { id: 'discussion', machine: null, named: false, name: 'thread-id', tabs: [] },
    { id: 'marked', machine: null, named: true, name: '↳ canopy/ready', tabs: [] },
    { id: 'custom', machine: null, named: true, name: 'My notes', tabs: [] },
    { id: 'agent', machine: null, named: true, name: '↳ chief-of-staff', tabs: [] },
    { id: 'remote', machine: 'remote', named: true, name: 'canopy/remote', tabs: [] },
    { id: 'other', machine: null, named: false, name: 'plain', tabs: [] },
  ];
  const terminal = (space, tab, label, tabLabel = label) => ({ labels: {
    'herdr.space': space, 'herdr.tab': tab, 'fleet.space': label, 'fleet.label': tabLabel,
  } });
  const terminals = [
    terminal('chief', 'coordinator', 'fleet:chief-of-staff', 'coordinator'),
    terminal('project', 'project-tab', 'fleet:canopy'),
    terminal('worktree', 'root', 'fleet:canopy/fix-login'),
    terminal('worktree', 'worker', 'fleet:canopy/fix-login', 'worker'),
    terminal('discussion', 'discussion-tab', 'fleet:canopy/explore'),
    terminal('marked', 'marked-tab', 'fleet:canopy/ready'),
    terminal('custom', 'custom-tab', 'fleet:canopy/custom'),
    terminal('agent', 'agent-tab', 'fleet:chief-of-staff'),
    terminal('remote', 'remote-tab', 'fleet:canopy/remote'),
    { labels: { 'herdr.space': 'other' } },
  ];
  const host = pollingHost({ now: 100_000 }, async () => reply({ ok: false, error: 'timeout' }));
  const copy = fixture({}, new Map(), { ...host, spaces, terminals });
  await poll(copy);
  assert.equal(copy.app.data.error, 'timeout');
  assert.deepEqual(copy.commands, [
    ['space.rename', { id: 'chief', name: 'chief-of-staff' }],
    ['tab.rename', { id: 'coordinator', name: 'coordinator' }],
    ['tab.rename', { id: 'worker', name: 'worker' }],
    ['space.rename', { id: 'discussion', name: 'canopy/explore' }],
    ['space.rename', { id: 'marked', name: 'canopy/ready' }],
  ]);
});

test('a thread space still named with the former marker gets its plain name once, and a reset gets it on a new panel', () => {
  const space = { id: 'discussion', machine: null, named: true, name: '↳ canopy/explore', tabs: [] };
  const host = { spaces: [space], terminals: [{ labels: { 'herdr.space': space.id, 'fleet.space': 'fleet:canopy/explore' } }] };
  const { app, commands } = fixture({}, new Map(), host);
  const rename = ['space.rename', { id: space.id, name: 'canopy/explore' }];
  app.name();
  app.name();
  assert.deepEqual(commands, [rename]);
  Object.assign(space, { named: true, name: 'canopy/explore' });
  app.name();
  assert.deepEqual(commands, [rename]);
  Object.assign(space, { named: false, name: 'thread-id' });
  const reopened = fixture({}, new Map(), host);
  reopened.app.name();
  assert.deepEqual(reopened.commands, [rename]);
  Object.assign(space, { named: true, name: '↳ canopy/other' });
  const custom = fixture({}, new Map(), host);
  custom.app.name();
  assert.deepEqual(custom.commands, []);
});

function nodes(tree) {
  if (Array.isArray(tree)) return tree.flatMap(nodes);
  return tree && typeof tree === 'object' ? [tree, ...tree.kids.flatMap(nodes)] : [];
}
function text(tree) {
  if (Array.isArray(tree)) return tree.map(text).join(' ');
  return typeof tree === 'string' ? tree : tree && typeof tree === 'object' ? tree.kids.map(text).join(' ') : '';
}
function find(tree, id) { return nodes(tree).find(n => n.attrs.id?.[0] === id); }
function topic(id, fact = 'Working', members = []) {
  return { id, name: id, kind: 'topic', fact, members, sessions: [], decisions: [] };
}

function data(stages = []) {
  return { ok: true, version: 1, stages, need: 0, hidden: 0, moreWork: 0, decided: 0, decidedItems: [], others: [], agents: [], reviews: 0, brief: null, clock: '12:00', daemonMb: 12 };
}

const turn = () => new Promise(resolve => setImmediate(resolve));
const reply = snapshot => ({ code: 0, stdout: JSON.stringify(snapshot), stderr: '' });
function pollingHost(clock, exec, config = { bin: '/fake', env: {} }) {
  return { clock, exec, readTextFile: async path => path.endsWith('.fleet.json') ? JSON.stringify(config) : null };
}
async function poll(...copies) {
  for (const copy of copies) copy.refresh(copy.cx);
  await Promise.all(copies.map(copy => copy.flush()));
}

test('scheduled polls keep their cadence with cold and jittering configuration reads', async () => {
  const clock = { now: 100_000 }, scheduled = [], reads = [];
  const schedule = (ms, task, repeat = false) => {
    const item = { at: clock.now + ms, ms, task, repeat, cancelled: false };
    scheduled.push(item);
    return { cancel() { item.cancelled = true; } };
  };
  const delays = [100, 10, 80, 5, 40, 10, 0];
  const copy = fixture({}, new Map(), {
    clock,
    timer: { after: schedule, every: (ms, task) => schedule(ms, task, true) },
    readTextFile: async () => { clock.now += delays.shift() ?? 0; return JSON.stringify({ bin: '/fake' }); },
    exec: async () => { reads.push(clock.now); return reply(data()); },
  });
  copy.app.refresh = copy.refresh;
  await poll(copy);
  const advance = async until => {
    for (;;) {
      scheduled.sort((a, b) => a.at - b.at);
      const next = scheduled.findIndex(item => !item.cancelled && item.at <= until);
      if (next < 0) break;
      const [item] = scheduled.splice(next, 1);
      clock.now = Math.max(clock.now, item.at);
      item.task(copy.cx);
      if (item.repeat && !item.cancelled) schedule(item.ms, item.task, true);
      await copy.flush();
    }
    clock.now = Math.max(clock.now, until);
  };
  await advance(130_500);
  assert.ok(reads.length >= 6, 'normal ticks must not skip a whole polling window');
  for (let i = 1; i < reads.length; i++) {
    assert.ok(reads[i] - reads[i - 1] <= 5_100, `read gap ${reads[i] - reads[i - 1]} exceeds polling interval plus configuration latency`);
  }
  copy.app.close();
  const count = reads.length;
  await advance(clock.now + 10_000);
  assert.equal(reads.length, count, 'closing a view stops its scheduled reads');
});

test('three concurrent copies share one exec and advance together on each poll window', async () => {
  const clock = { now: 100_000 }, shared = new Map();
  let calls = 0, finish;
  const host = pollingHost(clock, async () => { calls++; return new Promise(resolve => { finish = resolve; }); });
  const copies = [fixture({}, shared, host), fixture({}, shared, host), fixture({}, shared, host)];
  const pending = poll(...copies);
  await turn();
  assert.equal(calls, 1);
  clock.now += 100;
  finish(reply({ ...data(), clock: '12:01' }));
  await pending;
  for (const copy of copies) { assert.equal(copy.app.data.clock, '12:01'); assert.equal(copy.app.lastGood, clock.now); }
  clock.now += 4_899;
  await poll(...copies);
  assert.equal(calls, 1);
  for (const copy of copies) assert.equal(copy.app.lastGood, 100_100, 'cache reads do not renew freshness');
  clock.now = 105_000;
  const next = poll(...copies);
  await turn();
  assert.equal(calls, 2, 'expiry follows the request start, not the later completion');
  finish(reply({ ...data(), clock: '12:02' }));
  await next;
  for (const copy of copies) assert.equal(copy.app.data.clock, '12:02');
});

test('failed and malformed polls settle for every copy and recover in the next window', async () => {
  for (const result of [() => { throw Error('exec failed'); }, () => ({ code: 0, stdout: '{broken', stderr: '' })]) {
    const clock = { now: 100_000 }, shared = new Map();
    let calls = 0, broken = true;
    const host = pollingHost(clock, async () => { calls++; return broken ? result() : reply(data()); });
    const a = fixture({}, shared, host), b = fixture({}, shared, host);
    await poll(a, b);
    assert.equal(calls, 1); assert.equal(a.app.data.ok, false); assert.equal(b.app.data.ok, false);
    await poll(a, b);
    assert.equal(calls, 1);
    broken = false; clock.now += 5000;
    await poll(a, b);
    assert.equal(calls, 2); assert.equal(a.app.data.ok, true); assert.equal(b.app.data.ok, true);
  }
});

test('five failed polls retain the last good fetch and its true age in both shared views, then recover', async () => {
  const failures = [
    () => reply({ ok: false, error: 'timeout', detail: 'no board within 2000 ms' }),
    () => reply({ ok: false, error: 'error', detail: 'connect EACCES /s' }),
    () => { throw Error('exec failed'); },
    () => ({ code: 2, stdout: JSON.stringify(data()), stderr: 'board process failed' }),
    () => ({ code: 0, stdout: '{broken', stderr: '' }),
    () => reply({ ok: false, error: 'down', detail: 'connect ENOENT /s' }),
  ];
  for (const fail of failures) {
    const clock = { now: 100_000 }, shared = new Map();
    let calls = 0, broken = false;
    const host = pollingHost(clock, async () => { calls++; return broken ? fail() : reply(data()); });
    const copies = [fixture({}, shared, host), fixture({}, shared, host), fixture({}, shared, host)];
    await poll(...copies);
    clock.now += 4_000;
    await poll(...copies);
    for (const { app } of copies) assert.equal(app.lastGood, 100_000, 'consuming a shared receipt must not renew the fetch');
    broken = true;
    for (let n = 1; n <= 5; n++) {
      clock.now = 100_000 + n * 10_000;
      await poll(...copies);
      assert.equal(calls, n + 1, 'all views share each failed read');
      for (const { app, cx } of copies) {
        assert.equal(app.data.ok, true, 'failed polls must retain loaded data');
        assert.equal(app.lastGood, 100_000);
        assert.equal(clock.now - app.lastGood, n * 10_000, 'the age of the last good fetch keeps growing');
      }
      await poll(...copies);
      assert.equal(calls, n + 1, 'one read per shared receipt');
    }
    assert.equal(copies[0].app.stale(), true);
    broken = false; clock.now += 5_000;
    await poll(...copies);
    for (const { app } of copies) {
      assert.equal(app.lastGood, clock.now); assert.equal(app.stale(), false);
    }
  }
});

test('cold failures keep their category and never fabricate data', async () => {
  for (const [failure, error] of [
    [() => reply({ ok: false, error: 'down', detail: 'connect ENOENT /s' }), 'down'],
    [() => reply({ ok: false, error: 'timeout', detail: 'no board within 2000 ms' }), 'timeout'],
    [() => reply({ ok: false, error: 'error', detail: 'connect EACCES /s' }), 'error'],
    [() => { throw Error('exec failed'); }, 'error'],
    [() => ({ code: 1, stdout: JSON.stringify(data()), stderr: 'board process failed' }), 'error'],
  ]) {
    const copy = fixture({}, new Map(), pollingHost({ now: 100_000 }, async () => failure()));
    await poll(copy);
    assert.equal(copy.app.data.ok, false);
    assert.equal(copy.app.data.error, error);
    assert.equal(copy.app.lastGood, 0);
    assert.equal(copy.app.stale(), false);
  }
});

test('changing configuration cannot retain another configuration’s last good data on failure', async () => {
  const clock = { now: 100_000 };
  let config = { bin: '/a' };
  const copy = fixture({}, new Map(), {
    clock,
    readTextFile: async () => JSON.stringify(config),
    exec: async (_cmd, args) => args.includes('/a/fleet') ? reply(data()) : reply({ ok: false, error: 'timeout' }),
  });
  await poll(copy);
  assert.equal(copy.app.data.ok, true);
  config = { bin: '/b' };
  await poll(copy);
  assert.equal(copy.app.data.ok, false);
  assert.equal(copy.app.lastGood, 0);
  assert.equal(copy.app.data.error, 'timeout');
});

test('an abandoned reservation expires and its late reply cannot replace newer data', async () => {
  const clock = { now: 100_000 }, shared = new Map();
  let calls = 0, finish;
  const host = pollingHost(clock, async () => ++calls === 1 ? new Promise(resolve => { finish = resolve; }) : reply({ ...data(), clock: 'new' }));
  const a = fixture({}, shared, host), b = fixture({}, shared, host);
  const first = poll(a); await turn();
  clock.now += 3_001;
  await poll(b);
  assert.equal(calls, 2); assert.equal(b.app.data.clock, 'new');
  finish(reply({ ...data(), clock: 'old' })); await first;
  assert.equal(a.app.data.clock, 'new');
  await poll(b); assert.equal(b.app.data.clock, 'new'); assert.equal(calls, 2);
  assert.equal(a.executions[0][2].timeout, 2500);
});

test('closing the fetching copy releases its reservation for another live copy', async () => {
  const clock = { now: 100_000 }, shared = new Map();
  let calls = 0, finish;
  const host = pollingHost(clock, async () => ++calls === 1 ? new Promise(resolve => { finish = resolve; }) : reply(data()));
  const a = fixture({}, shared, host), b = fixture({}, shared, host);
  const first = poll(a); await turn(); a.app.close();
  await poll(b);
  assert.equal(calls, 2); assert.equal(b.app.data.ok, true);
  finish(reply({ ...data(), clock: 'closed' })); await first;
  await poll(b); assert.notEqual(b.app.data.clock, 'closed');
});

test('shared polls isolate binaries and environments while normalizing environment order', async () => {
  const clock = { now: 100_000 }, shared = new Map();
  let calls = 0;
  const make = config => fixture({}, shared, pollingHost(clock, async () => { calls++; return reply(data()); }, config));
  const a = make({ bin: '/fake', env: { FLEET_DATA_DIR: '/a', FLEET_CONFIG_DIR: '/config' } });
  const same = make({ bin: '/fake', env: { FLEET_CONFIG_DIR: '/config', FLEET_DATA_DIR: '/a' } });
  const other = make({ bin: '/fake', env: { FLEET_DATA_DIR: '/b', FLEET_CONFIG_DIR: '/config' } });
  const binary = make({ bin: '/new', env: { FLEET_DATA_DIR: '/a', FLEET_CONFIG_DIR: '/config' } });
  await poll(a, same, other, binary);
  assert.equal(calls, 3);
});

test('a backward clock jump does not retain a future-dated snapshot or reservation', async () => {
  const clock = { now: 100_000 }, shared = new Map();
  let calls = 0;
  const a = fixture({}, shared, pollingHost(clock, async () => { calls++; return reply(data()); }));
  await poll(a); clock.now -= 10_000; await poll(a);
  assert.equal(calls, 2);
});

test('opening copies and replacing question identities at equal counts leaves delivery to the daemon', () => {
  const { app, notices } = fixture();
  app.data = data(); app.loaded = true; app.config = { bin: '/fake', env: {} };
  app.render({});
  for (const id of ['question-a', 'question-b']) {
    const q = { ...topic(id), kind: 'question', decisions: [{ kind: 'question', id, text: id, options: [] }] };
    app.data = { ...data([{ stage: 'needs', topics: [q] }]), need: 1 };
    app.alertUncovered(app.data); app.render({});
  }
  assert.equal(notices.length, 0);
});

test('non-question and hidden actions still alert once across copies, while stale snapshots cannot replay them', () => {
  const shared = new Map(), a = fixture({}, shared), b = fixture({}, shared);
  a.app.config = b.app.config = { bin: '/fake', env: {} };
  const snapshot = (id, at, hidden = 0) => ({ ...data([{ stage: 'needs', topics: id ? [{ ...topic(id), kind: 'unknown', decisions: [{ id, kind: 'unknown', label: 'Unknown effect' }] }] : [] }]), at, hidden });
  a.app.alertUncovered(snapshot(null, '2026-11-09T10:00:00Z'));
  b.app.alertUncovered(snapshot('effect', '2026-11-09T10:00:01Z'));
  a.app.alertUncovered(snapshot('effect', '2026-11-09T10:00:01Z'));
  a.app.alertUncovered(snapshot(null, '2026-11-09T10:00:00Z'));
  a.app.alertUncovered(snapshot('effect', '2026-11-09T10:00:01Z'));
  assert.equal(a.notices.length + b.notices.length, 1);
  a.app.alertUncovered(snapshot('replacement', '2026-11-09T10:00:02Z', 2));
  b.app.alertUncovered(snapshot('replacement', '2026-11-09T10:00:02Z', 2));
  assert.equal(a.notices.length + b.notices.length, 2);
  assert.equal(a.notices[0].action, undefined);
});

test('mod alerts cover only proposal, unknown and trust; daemon-owned needs stay silent', () => {
  const { app, notices } = fixture(); app.config = { bin: '/fake', env: {} };
  app.alertUncovered({ ...data(), at: new Date().toISOString() });
  for (const kind of ['blocked', 'pane', 'topic', 'question']) {
    app.alertUncovered({ ...data([{ stage: 'needs', topics: [{ ...topic(kind), decisions: [{ kind, id: kind }] }] }]), at: new Date().toISOString() });
  }
  assert.equal(notices.length, 0);
  for (const kind of ['proposal', 'unknown', 'trust']) {
    app.alertUncovered({ ...data([{ stage: 'needs', topics: [{ ...topic(kind), decisions: [{ kind, id: kind }] }] }]), at: new Date().toISOString() });
  }
  assert.equal(notices.length, 3);
  for (const notice of notices) assert.equal(notice.action, undefined);
});

test('desktop silence tracks hidden increases and proposals but still warns on unknown effects', () => {
  const { app, notices } = fixture(); app.config = { bin: '/fake', env: {} };
  const board = (kind, hidden, desktopQuiet) => ({
    ...data([{ stage: 'needs', topics: [{ ...topic(kind), decisions: [{ kind, id: kind }] }] }]),
    at: new Date().toISOString(), hidden, desktopQuiet,
  });
  app.alertUncovered(board('question', 0, true));
  app.alertUncovered(board('proposal', 4, true));
  app.alertUncovered(board('trust', 5, true));
  app.alertUncovered(board('proposal', 5, false));
  assert.equal(notices.length, 0);
  app.alertUncovered(board('unknown', 9, true));
  assert.equal(notices.length, 1);
  assert.match(notices[0].body, /^1 new action/);
});

test('a clock rollback cannot suppress future uncovered actions indefinitely', () => {
  const { app, notices } = fixture(); app.config = { bin: '/fake', env: {} };
  app.alertUncovered({ ...data(), at: new Date(Date.now() + 7_200_000).toISOString() });
  app.alertUncovered({ ...data([{ stage: 'needs', topics: [{ ...topic('new'), decisions: [{ kind: 'unknown', id: 'new' }] }] }]), at: new Date().toISOString() });
  assert.equal(notices.length, 1);
});

function ready(app, snapshot) {
  app.loaded = true; app.config = { bin: '/fake', env: {} }; app.lastGood = Date.now(); app.data = snapshot;
}
function click(tree, id, cx) { const node = find(tree, id); assert.ok(node, `Missing ${id}`); node.attrs.on_click[0]({}, cx); }

const SIDEBAR = { id: 'root', children: [{ id: 'sidebar', size: { px: 268 } }, { id: 'main' }] };
const RAIL = { id: 'root', children: [{ id: 'sidebar', size: { px: 44 } }, { id: 'main' }] };
function fleetTerminal(space, label, { labels = {}, ...facts } = {}) {
  return { state: 'live', ...facts, labels: { 'herdr.space': space, 'fleet.space': label, ...labels } };
}
function spacesHost(extra = {}) {
  const spaces = [
    { id: 'zeta', machine: null, name: 'zeta' },
    { id: 'explore', machine: null, name: 'canopy/explore', status: 'working' },
    { id: 'chief', machine: null, name: 'chief-of-staff', active: true },
    { id: 'canopy', machine: null, name: 'canopy', status: 'done' },
    { id: 'custom', machine: null, name: 'canopy/My notes' },
    { id: 'mixed', machine: null, name: 'canopy/old', status: 'blocked' },
    { id: 'remote', machine: 'mac', name: 'canopy/remote' },
    { id: 'plain', machine: null, name: 'plain' },
    { id: 'away', machine: null, name: 'notes' },
    { id: 'gone', machine: null, name: 'canopy/gone' },
  ];
  const terminals = [
    fleetTerminal('zeta', 'fleet:zeta', { labels: { 'fleet.project': 'zeta' } }),
    fleetTerminal('explore', 'fleet:canopy/explore', { created_ms: 5, labels: { 'fleet.thread': 't1' } }),
    fleetTerminal('explore', 'fleet:canopy/explore', { created_ms: 9, labels: { 'fleet.thread': 't1', 'fleet.state': 'needs you' } }),
    fleetTerminal('chief', 'fleet:chief-of-staff', { labels: { 'fleet.project': '-' } }),
    fleetTerminal('canopy', 'fleet:zeta/old', { state: 'ended', created_ms: 1, labels: { 'fleet.thread': 't1', 'fleet.state': 'needs you' } }),
    fleetTerminal('canopy', 'fleet:canopy', { created_ms: 2, labels: { 'fleet.project': 'canopy' } }),
    fleetTerminal('custom', 'fleet:canopy/custom', { labels: { 'fleet.thread': 't2' } }),
    fleetTerminal('mixed', 'fleet:zeta', { created_ms: 20, labels: { 'fleet.project': 'zeta' } }),
    fleetTerminal('mixed', 'fleet:canopy/old', { created_ms: 10, labels: { 'fleet.thread': 't3' } }),
    fleetTerminal('remote', 'fleet:canopy/remote'),
    { labels: { 'herdr.space': 'plain' } },
    fleetTerminal('away', 'fleet:canopy/away', { address: 'mac/term-1' }),
    fleetTerminal('gone', 'fleet:canopy/gone', { state: 'ended', labels: { 'fleet.state': 'needs you' } }),
  ];
  return { spaces: spaces.map(space => ({ tabs: [], ...space })), terminals, layout: SIDEBAR, ...extra };
}
function spaceOrder(tree, host) {
  const rows = new Set(host.spaces.map(space => `space-${space.id}`));
  return nodes(tree).map(n => n.attrs.id?.[0]).filter(id => id && (id.startsWith('heading-space-group:') || rows.has(id)));
}
const PR = { number: 12, state: 'OPEN', url: 'https://github.com/acme/canopy/pull/12' };
function prBoard() {
  return data([{ stage: 'work', title: 'Work', topics: [topic('canopy', 'Working', [
    { id: 't1', slug: 'other-slug', pr: PR },
    { id: 'elsewhere', slug: 'custom', pr: { ...PR, number: 13 } },
  ])] }]);
}

test('any view but the bar renders the spaces list', () => {
  for (const props of [{ view: 'spaces' }, { view: 'board' }, {}, { view: 'decided' }, { view: 'sidebar' }]) {
    const { app, cx } = fixture(props, new Map(), spacesHost());
    assert.ok(find(app.render(cx), 'space-list'), JSON.stringify(props));
  }
});

test('T9: the spaces view groups Fleet agents, then each project with its threads only, then other spaces with project agents', () => {
  const host = spacesHost();
  const { app, cx } = fixture({ view: 'spaces' }, new Map(), host);
  let tree = app.render(cx);
  assert.deepEqual(spaceOrder(tree, host), [
    'heading-space-group:fleet', 'space-chief',
    'heading-space-group:project:canopy', 'space-explore', 'space-custom', 'space-mixed', 'space-gone',
    'heading-space-group:others',
  ], 'other spaces start folded');
  click(tree, 'heading-space-group:others', cx);
  tree = app.render(cx);
  const order = spaceOrder(tree, host);
  assert.deepEqual(order.slice(-6), ['heading-space-group:others', 'space-zeta', 'space-canopy', 'space-remote', 'space-plain', 'space-away']);
  const rows = order.filter((id) => !id.startsWith('heading-'));
  assert.deepEqual([...rows].sort(), host.spaces.map((space) => `space-${space.id}`).sort(), 'each space appears exactly once');
  assert.equal(find(tree, 'heading-space-group:project:zeta'), undefined);
  assert.equal(text(find(tree, 'space-name-explore')), 'explore');
  assert.equal(find(tree, 'space-name-explore').attrs.tooltip[0], 'canopy/explore');
  assert.equal(text(find(tree, 'space-name-custom')), 'canopy/My notes');
  assert.equal(text(find(tree, 'space-name-gone')), 'gone');
  assert.equal(text(find(tree, 'space-name-mixed')), 'old');
  assert.equal(text(find(tree, 'space-name-remote')), 'canopy/remote');
  assert.ok(find(tree, 'space-branch-explore'), 'a thread shows its branch');
  assert.equal(find(tree, 'space-branch-canopy'), undefined);
  assert.match(text(find(tree, 'heading-space-group:project:canopy')), /canopy 2/);
  assert.match(text(tree), /Spaces/);
});

test('T10: a group heading counts the rows that need you, folded or not', () => {
  const theme = { blocked: '#blocked', dim: '#dim', working: '#working', done: '#done' };
  const host = spacesHost({ theme });
  host.spaces.find((space) => space.id === 'canopy').status = 'blocked';
  const { app, cx } = fixture({ view: 'spaces' }, new Map(), host);
  let tree = app.render(cx);
  assert.equal(text(find(tree, 'heading-space-group:others')).trim(), 'Other spaces 1');
  assert.equal(find(tree, 'heading-space-group:others').attrs.text_color[0], '#blocked');
  assert.equal(find(tree, 'space-canopy'), undefined);
  click(tree, 'heading-space-group:project:canopy', cx);
  tree = app.render(cx);
  assert.equal(text(find(tree, 'heading-space-group:project:canopy')).trim(), 'canopy 2');
  assert.equal(text(find(tree, 'heading-space-group:fleet')).trim(), 'Fleet');
  assert.equal(find(tree, 'heading-space-group:fleet').attrs.text_color[0], '#dim');
});

test('only a row that needs you has a mark', () => {
  const host = spacesHost({ theme: { blocked: '#blocked' } });
  const { app, cx } = fixture({ view: 'spaces' }, new Map(), host);
  app.folds['space-group:others'] = false;
  const tree = app.render(cx);
  const status = id => find(tree, `space-status-${id}`);
  for (const id of ['explore', 'mixed']) {
    assert.equal(status(id).attrs.tooltip[0], 'needs you');
    assert.equal(status(id).attrs.text_color[0], '#blocked');
    assert.equal(text(status(id)), '●');
  }
  for (const id of ['canopy', 'gone', 'chief', 'zeta']) {
    assert.equal(status(id).attrs.tooltip, undefined, id);
    assert.equal(text(status(id)), '', id);
  }
  host.terminals = host.terminals.filter(terminal => terminal.labels['fleet.state'] !== 'needs you');
  assert.equal(text(find(app.render(cx), 'space-status-explore')), '', 'a working thread has no mark');
});

test('T11: a flagged PR marks its own thread; a failed or resolved thread is left out unless it needs you', () => {
  const host = spacesHost();
  host.terminals = host.terminals.filter(terminal => terminal.labels['fleet.state'] !== 'needs you');
  host.spaces.find((space) => space.id === 'mixed').status = undefined;
  const { app, cx } = fixture({ view: 'spaces' }, new Map(), host);
  const board = (stages, flags) => ({ ...data([{ stage: 'checks', title: 'Checks', topics: [topic('canopy', 'Working', [
    { id: 't1', slug: 'explore', state: 'sleeping', stage: stages[0], pr: PR },
    { id: 't2', slug: 'custom', state: 'sleeping', stage: stages[1] },
    { id: 't3', slug: 'old', state: 'sleeping', stage: stages[2] },
  ])] }]), prs: { total: 1, read: 1, forYou: flags ? 1 : 0, notes: [], groups: [{ key: 'merge', title: 'To merge', count: 1, forYou: flags ? 1 : 0, items: [{ repo: 'acme/canopy', number: 12, title: 'x', fact: 'y', forYou: flags }] }] } });
  ready(app, board(['checks', 'failed', 'done'], true));
  let tree = app.render(cx);
  assert.equal(find(tree, 'space-status-explore').attrs.tooltip[0], 'needs you');
  assert.equal(find(tree, 'space-custom'), undefined, 'failed');
  assert.equal(find(tree, 'space-mixed'), undefined, 'resolved');
  assert.equal(find(tree, 'space-name-explore').attrs.tooltip[0], 'canopy/explore · #12 open');
  assert.equal(nodes(tree).some((node) => node.attrs.id?.[0]?.startsWith('space-step-')), false, 'no step word');
  ready(app, board(['failed', 'checks', 'failed'], true));
  host.spaces.find((space) => space.id === 'mixed').status = 'blocked';
  tree = app.render(cx);
  assert.ok(find(tree, 'space-explore'), 'failed with a flagged PR');
  assert.ok(find(tree, 'space-mixed'), 'failed and blocked');
  assert.equal(text(find(tree, 'space-status-custom')), '');
  ready(app, board(['failed', 'failed', 'failed'], false)); app.lastGood = Date.now() - 31_000;
  assert.ok(find(app.render(cx), 'space-explore'), 'a stale board hides nothing');
});

const need = (id, kind, extra = {}) => ({ ...topic(id), kind, decisions: kind === 'proposal' ? [] : [{ kind, id, label: id }], ...extra });
const REQUEST = { repo: 'acme/web', number: 1290, title: 'checkout copy', author: 'rae', createdAt: '2026-12-01T10:00:00Z' };

test('the bar counts what waits by category, then the active threads', () => {
  const { app, cx } = fixture({ view: 'bar' }, new Map(), { theme: { blocked: '#blocked', muted: '#muted' } });
  assert.equal(text(app.render(cx)), 'fleet', 'nothing read yet');
  const needs = (...topics) => [{ stage: 'needs', topics }];
  const prs = (forYou, requests) => ({ total: 1, read: 1, forYou, notes: [], groups: [], requests });
  ready(app, { ...data(needs(need('q', 'question'), need('p', 'proposal'), need('u', 'unknown'), need('t', 'trust'))), hidden: 2, prs: prs(1, [REQUEST]) });
  assert.match(text(app.render(cx)), /^\s*2 questions · 1 PR · 1 review · 4 autres\s*$/);
  ready(app, { ...data(needs({ ...need('q', 'question'), decisions: [{ kind: 'question', id: 'a' }, { kind: 'question', id: 'b' }] })), prs: null });
  assert.match(text(app.render(cx)), /^\s*2 questions\s*$/, 'one per decision');
  ready(app, data(needs(need('b', 'blocked'))));
  assert.match(text(app.render(cx)), /^\s*1 autre\s*$/);
  ready(app, { ...data([{ stage: 'progress', topics: [topic('x', '', [{ id: 'a', stage: 'progress' }, { id: 'b', stage: 'failed' }, { id: 'c', stage: 'done' }])] }]), moreLive: 1, prs: prs(0, []) });
  assert.equal(text(app.render(cx)), '2 threads actifs');
  ready(app, data());
  assert.equal(text(app.render(cx)), '0 thread actif');
});

test('the bar says when the board cannot be read or is old', async () => {
  const clock = { now: 100_000 };
  let broken = true;
  const copy = fixture({ view: 'bar' }, new Map(), pollingHost(clock, async () => broken ? reply({ ok: false, error: 'down' }) : reply(data())));
  await poll(copy);
  assert.equal(text(copy.app.render(copy.cx)), 'fleet illisible');
  broken = false; clock.now += 5_000;
  await poll(copy);
  assert.equal(text(copy.app.render(copy.cx)), '0 thread actif');
  broken = true; clock.now += 31_000;
  await poll(copy);
  assert.match(text(find(copy.app.render(copy.cx), 'bar-stale')), /fleet pas à jour/);
});

test('a click or Enter on the bar opens the window', () => {
  const { app, cx, commands } = fixture({ view: 'bar' });
  click(app.render(cx), 'bar', cx);
  find(app.render(cx), 'bar').attrs.on_key_down[0]({ key: 'enter' }, cx);
  assert.deepEqual(commands, [['mod.open', { name: 'fleet' }], ['mod.open', { name: 'fleet' }]]);
});

const QUESTION = { kind: 'question', id: 'q1', label: 'Ship?', text: 'Ship **now**?', options: [{ key: 'yes', label: 'Ship it' }, { key: 'no', label: 'Wait' }], recommended: 'yes', recommendedText: null, seen: 'tok1' };
const PROPOSAL = { summary: 'Merge acme/web #4', tool: 'github.merge', agent: 'coordinator', project: 'web', expiresAt: 0, args: '{\n  "pr": 4\n}' };
const asks = (...topics) => data([{ stage: 'needs', topics }]);
const question = (extra = {}) => ({ ...need('q', 'question'), age: '3m', members: [{ id: 't1', project: 'web', slug: 'checkout', stage: 'needs' }], decisions: [{ ...QUESTION, ...extra }] });
/** An open window over a board the test can change. */
async function openWindow(board, host = {}) {
  const clock = { now: 100_000 };
  const state = { board, result: { code: 0, stdout: '', stderr: '' } };
  const polling = pollingHost(clock, async (_command, args) => args.includes('topo') ? reply(state.board) : state.result);
  const copy = fixture({ overlay: 'o1' }, new Map(), { ...polling, ...host });
  await poll(copy);
  copy.app.refresh = copy.refresh;
  const verbs = () => copy.executions.map(([, args]) => [...args].slice(args.findIndex(arg => arg.endsWith('/fleet')) + 1)).filter(([verb]) => verb !== 'topo');
  const reread = async next => { state.board = next; clock.now += 5_000; await poll(copy); };
  // The search field is the window's first input; reply fields follow.
  return { ...copy, state, verbs, reread, search: copy.inputs[0], replies: () => copy.inputs.slice(1), tree: () => copy.app.render(copy.cx), press: id => click(copy.app.render(copy.cx), id, copy.cx) };
}

test('the window gives the keyboard to its search field, closes on Esc and shows the bound shortcut', async () => {
  const w = await openWindow(data(), { keys: [{ section: 'global', keys: 'cmd-shift-f', action: 'mod.open:fleet' }] });
  assert.equal(w.search.focused, 1);
  assert.equal(w.handle.focused, 0);
  assert.match(text(w.tree()), /cmd-shift-f/);
  assert.match(text(w.tree()), /Rien ne t'attend\. 0 thread avance seul\./);
  const key = find(w.tree(), 'window').attrs.on_key_down[0];
  key({ key: 'a' }, w.cx);
  assert.deepEqual(w.closed, []);
  key({ key: 'escape' }, w.cx);
  assert.deepEqual(w.closed, ['o1']);
  w.timers.find(([ms]) => ms === 600)[1]();
  assert.equal(w.search.focused, 2, 'it takes the keyboard again once the window is drawn');
  find(w.tree(), 'window').attrs.on_mouse_down[1]({}, w.cx);
  find(w.tree(), 'tab-prs').attrs.on_mouse_down[1]({}, w.cx);
  find(w.tree(), 'window-close').attrs.on_mouse_down[1]({}, w.cx);
  assert.equal(w.search.focused, 5, 'a press anywhere gives the keyboard back to the search field');
  find(w.tree(), 'search').attrs.on_mouse_down[1]({}, w.cx);
  assert.equal(w.search.focused, 6, 'a press around the field gives it the keyboard');
  assert.equal(w.handle.focused, 0);
  w.press('window-close');
  assert.deepEqual(w.closed, ['o1', 'o1']);
});

test('a press on a control of the window does not drag it', async () => {
  const w = await openWindow(asks(question()));
  for (const id of ['tab-prs', 'option-q1-yes', 'send-q1', 'reply-q1', 'search', 'window-close']) {
    let stopped = 0;
    find(w.tree(), id).attrs.on_mouse_down[1]({}, { stop_propagation: () => stopped++ });
    assert.equal(stopped, 1, id);
  }
});

test('a question is answered by an option with the token it was drawn with, and the board is read again', async () => {
  const w = await openWindow(asks(question()));
  assert.match(text(w.tree()), /web · checkout/);
  assert.match(text(w.tree()), /Recommandé : Ship it/);
  w.press('option-q1-yes');
  w.press('option-q1-no');
  await w.flush();
  assert.deepEqual(w.verbs(), [['answer-question', 'q1', '--key=yes', '--seen=tok1']], 'one action at a time');
  assert.equal(w.executions.filter(([, args]) => args.includes('topo')).length, 2, 'read again within the poll window');
});

test('a reply keeps the token of the question it was begun on, then the one shown when it is edited after a refusal', async () => {
  const w = await openWindow(asks(question()));
  const [input] = w.replies();
  input.type('--no');
  await w.reread(asks(question({ text: 'Ship tomorrow?', seen: 'tok2' })));
  assert.equal(w.replies().length, 1, 'the input survives a read');
  w.state.result = { code: 1, stdout: '', stderr: 'the question changed' };
  w.press('send-q1');
  await w.flush();
  assert.deepEqual(w.verbs(), [['answer-question', 'q1', '--text=--no', '--seen=tok1']]);
  assert.match(text(find(w.tree(), 'problem-q1')), /the question changed/);
  assert.equal(input.released, 0, 'the words stay');
  input.handlers.submit({}, w.cx);
  await w.flush();
  assert.deepEqual(w.verbs()[1], ['answer-question', 'q1', '--text=--no', '--seen=tok1'], 'a second click is no second reading');
  w.state.result = { code: 0, stdout: '', stderr: '' };
  input.type('--no!');
  input.handlers.submit({}, w.cx);
  await w.flush();
  assert.deepEqual(w.verbs()[2], ['answer-question', 'q1', '--text=--no!', '--seen=tok2']);
  input.type('');
  await w.reread(asks(question({ seen: 'tok3' })));
  input.handlers.submit({}, w.cx);
  await w.flush();
  assert.equal(w.verbs().length, 3, 'an empty reply sends nothing');
  await w.reread(data());
  assert.equal(input.released, 1, 'the input goes with its question');
});

test('closing the window releases its inputs', async () => {
  const w = await openWindow(asks(question()));
  w.app.close();
  assert.deepEqual(w.inputs.map(input => input.released), [1, 1], 'the search field and the reply');
  const focused = w.search.focused;
  w.timers.find(([ms]) => ms === 600)[1]();
  assert.equal(w.search.focused, focused, 'a closed window leaves its released field alone');
});

test('grouped questions never offer a partial reply, even after an ordinary read', async () => {
  const w = await openWindow(asks(question({})));
  assert.equal(w.replies().length, 1);
  await w.reread(asks(question({ grouped: true })));
  assert.equal(w.replies()[0].released, 1);
  assert.equal(find(w.tree(), 'reply-q1'), undefined);
  assert.equal(find(w.tree(), 'option-q1-yes'), undefined);
  assert.match(text(w.tree()), /Fleet Desktop/);
  assert.doesNotMatch(text(w.tree()), /fleet context --question/);
});

test('a question the feed cannot show faithfully is answered from the CLI', async () => {
  const w = await openWindow(asks(question({ seen: null })));
  assert.equal(w.replies().length, 0);
  assert.equal(find(w.tree(), 'option-q1-yes'), undefined);
  assert.match(text(w.tree()), /fleet context --question q1/);
});

test('a proposal shows what it does and is approved, or rejected with a reason', async () => {
  const w = await openWindow(asks(need('p1', 'proposal', { proposal: PROPOSAL })));
  assert.match(text(w.tree()), /coordinator · web.*Merge acme\/web #4.*github\.merge.*"pr": 4/);
  w.press('approve-p1');
  await w.flush();
  w.press('reject-p1');
  assert.equal(find(w.tree(), 'approve-p1'), undefined, 'a reason comes next');
  w.press('reject-p1-style');
  await w.flush();
  assert.deepEqual(w.verbs(), [['approve', 'p1'], ['reject', 'p1', '--reason', 'style']]);
});

test('a proposal the feed cannot show in full is decided from the CLI', async () => {
  for (const proposal of [{ ...PROPOSAL, args: null }, null]) {
    const w = await openWindow(asks(need('p1', 'proposal', { proposal })));
    assert.equal(find(w.tree(), 'approve-p1'), undefined);
    assert.match(text(w.tree()), /fleet context --proposal p1/);
  }
});

test('everything else that waits is shown with the line that settles it', async () => {
  const w = await openWindow({ ...asks(need('u1', 'unknown'), need('/r/a b', 'trust'), need('s1', 'blocked', { excerpt: 'twice', decisions: [{ kind: 'blocked', id: 's1', label: 'twice' }] })), hidden: 2, prs: { forYou: 3, notes: [], groups: [], requests: [REQUEST] } });
  const all = text(w.tree());
  assert.equal(text(find(w.tree(), 'tab-yours')), 'À toi (9)');
  for (const line of ['fleet settle u1 done|failed', "cd '/r/a b' && claude", 'fleet jump s1', '2 autres dans fleet topo', '3 autres dans fleet topo', '#1290 web · checkout copy']) assert.ok(all.includes(line), line);
  assert.equal(all.split('twice').length, 2, 'a label that repeats the excerpt is shown once');
});

test('the PR tab groups by next action and opens a PR', async () => {
  const row = (number, forYou = false) => ({ repo: 'acme/web', number, title: `pr ${number}`, fact: 'fact', forYou });
  const group = (key, items, count = items.length) => ({ key, title: key, count, forYou: 0, items });
  const w = await openWindow({ ...data(), prs: { forYou: 1, notes: ['one repo unread'], requests: [REQUEST], groups: [group('merge', [row(1, true)]), group('feedback', [row(2)]), group('blocked', [row(3)]), group('progress', [row(4)], 6)] } });
  assert.equal(text(find(w.tree(), 'tab-prs')), 'PR (10)', 'the tab counts every PR it lists');
  assert.equal(text(find(w.tree(), 'tab-work')), 'Chantiers', 'an empty tab has no count');
  w.press('tab-prs');
  assert.match(text(w.tree()), /À reviewer.*#1290.*CI rouge · conflit.*#3.*Retours.*#2.*Prêt à merger.*#1.*En attente.*#4.*5 autres dans fleet topo.*one repo unread/);
  w.press('pr-acme/web-3');
  assert.deepEqual(w.urls, ['https://github.com/acme/web/pull/3']);
});

test('the work tab folds projects and focuses a thread that has a live local terminal', async () => {
  const member = (id, extra = {}) => ({ id, project: 'web', slug: id, stage: 'progress', fact: 'Working', ...extra });
  const board = { ...data([{ stage: 'progress', topics: [topic('x', '', [member('t1', { pr: { number: 7, waiting: 'checks failed' } }), member('t2', { note: 'writing tests' }), member('t3', { stage: 'done' })])] }]), moreLive: 2 };
  const w = await openWindow(board, { terminals: [
    { address: 'remote/9', state: 'live', labels: { 'fleet.thread': 't2' } },
    { address: '4', state: 'live', labels: { 'fleet.thread': 't1' } },
  ] });
  w.press('tab-work');
  assert.match(text(find(w.tree(), 'work:web')), /web 2 threads · 1 PR · 1 CI rouge/);
  assert.match(text(w.tree()), /2 autres dans fleet topo/);
  assert.equal(find(w.tree(), 'thread-t1'), undefined, 'folded at first');
  w.press('work:web');
  assert.equal(find(w.tree(), 'thread-t3'), undefined, 'resolved');
  assert.match(text(find(w.tree(), 'thread-t2')), /writing tests/);
  assert.equal(find(w.tree(), 'thread-t2').attrs.on_click, undefined, 'no local terminal');
  w.press('thread-t1');
  assert.deepEqual(w.commands, [['pane.focus', { terminal: '4' }]]);
  assert.deepEqual(w.closed, []);
});

const workBoard = (...members) => data([{ stage: 'progress', topics: [topic('x', '', members.map(([id, state]) => ({ id, project: 'web', slug: id, stage: 'progress', state, fact: 'Working' })))] }]);
async function workWindow(board, host) {
  const w = await openWindow(board, host);
  w.press('tab-work');
  w.press('work:web');
  return w;
}

test('a click on a sleeping thread wakes it with an owner steer, then focuses its terminal', async () => {
  const terminals = [];
  const w = await workWindow(workBoard(['t1', 'sleeping'], ['t2', 'blocked']), { terminals });
  assert.match(text(find(w.tree(), 'thread-t1')), /en sleep/);
  assert.equal(find(w.tree(), 'thread-t2').attrs.on_click, undefined, 'neither live nor asleep');
  w.press('thread-t1');
  assert.match(text(find(w.tree(), 'thread-t1')), /réveil…/);
  assert.equal(find(w.tree(), 'thread-t1').attrs.on_click, undefined, 'one wake at a time');
  terminals.push({ address: '5', state: 'live', labels: { 'fleet.thread': 't1' } });
  await w.flush();
  assert.deepEqual(w.verbs(), [['thread', 'steer', 't1', '--request', 'The owner reopened this thread from the Fleet window: give your status in one line, then wait.']]);
  assert.deepEqual(w.commands, [['pane.focus', { terminal: '5' }]]);
});

test('a wake that fleet refuses or that brings no terminal says so on the thread', async () => {
  const w = await workWindow(workBoard(['t1', 'sleeping']));
  w.state.result = { code: 1, stdout: '', stderr: 'only active threads receive steering' };
  w.press('thread-t1');
  await w.flush();
  assert.match(text(find(w.tree(), 'problem-t1')), /only active threads receive steering/);
  w.state.result = { code: 0, stdout: '', stderr: '' };
  w.press('thread-t1');
  const late = w.flush();
  await turn();
  w.context.Date.now = () => Infinity;
  await late;
  assert.match(text(find(w.tree(), 'problem-t1')), /Pas de terminal après 90 s/);
  assert.deepEqual(w.commands, []);
});

test('a hovered thread is put to sleep or closed as done or abandoned after a second click', async () => {
  const terminals = [{ address: '4', state: 'live', labels: { 'fleet.thread': 't1' } }];
  const w = await workWindow(workBoard(['t1', 'working'], ['t2', 'sleeping']), { terminals });
  assert.equal(find(w.tree(), 'resolve-t1'), undefined, 'tools show on hover');
  const hover = (id, on) => find(w.tree(), `thread-${id}`).attrs.on_hover[0](on, w.cx);
  hover('t2', true);
  assert.equal(find(w.tree(), 'sleep-t2'), undefined, 'a sleeping thread has nothing to put to sleep');
  hover('t2', false);
  hover('t1', true);
  let stopped = 0;
  find(w.tree(), 'sleep-t1').attrs.on_click[0]({}, { ...w.cx, stop_propagation: () => stopped++ });
  await w.flush();
  assert.equal(stopped, 1, 'the row under it is not focused');
  assert.deepEqual(w.commands, []);
  w.press('resolve-t1');
  hover('t1', false);
  assert.equal(find(w.tree(), 'resolve-t1'), undefined);
  assert.match(text(find(w.tree(), 'thread-t1')), /Terminé.*Abandonné/);
  w.press('resolve-t1-abandoned');
  await w.flush();
  assert.equal(find(w.tree(), 'resolve-t1-done'), undefined, 'the choice goes with the action');
  assert.deepEqual(w.verbs(), [['thread', 'sleep', 't1'], ['thread', 'resolve', 't1', '--reason', 'abandoned']]);
});

const searchMember = (id, project, extra = {}) => ({ id, project, slug: id, stage: 'progress', fact: 'Working', ...extra });
const prItem = (number, title, forYou = false) => ({ repo: 'acme/web', number, title, fact: 'fact', forYou });
/** Fifteen live threads in two projects (the question's own thread among them), PRs, a review request and one hidden need. */
function searchBoard(...extra) {
  const web = Array.from({ length: 12 }, (_, at) => searchMember(`web-${at}`, 'web', at === 4 ? { slug: 'pay-card', pr: { number: 1234, waiting: 'checks failed' } } : at === 5 ? { pr: { number: 77 } } : {}));
  const api = [searchMember('api-0', 'api', { note: 'writing tests' }), searchMember('api-1', 'api', { state: 'sleeping' }), ...extra];
  const prs = { forYou: 2, notes: ['one repo unread'], requests: [REQUEST], groups: [
    { key: 'merge', title: 'merge', count: 1, forYou: 1, items: [prItem(1234, 'pay with card', true)] },
    { key: 'progress', title: 'progress', count: 4, forYou: 0, items: [prItem(88, 'docs')] },
  ] };
  return { ...data([{ stage: 'needs', topics: [question()] }, { stage: 'progress', topics: [topic('x', '', [...web, ...api])] }]), moreLive: 2, hidden: 1, prs };
}
const rowIds = tree => nodes(tree).map(n => n.attrs.id?.[0]).filter(id => /^(thread-|work:|pr-|yours-|question-|other-|more-|no-match)/.test(id ?? ''));
const bodyKids = w => find(w.tree(), 'window-body').kids;

test('typing filters the work tab to the matching threads under their project header, unfolded, with whole-project counts', async () => {
  const w = await openWindow(searchBoard());
  w.press('tab-work');
  assert.equal(find(w.tree(), 'thread-web-4'), undefined, 'folded at first');
  w.search.type('1234');
  assert.deepEqual(rowIds(w.tree()), ['work:web', 'thread-web-4']);
  assert.match(text(find(w.tree(), 'work:web')), /web 13 threads · 2 PR · 1 CI rouge/);
  for (const [query, ids] of [['WRITING', ['work:api', 'thread-api-0']], ['en sleep', ['work:api', 'thread-api-1']], ['api', ['work:api', 'thread-api-0', 'thread-api-1']], ['#77', ['work:web', 'thread-web-5']], ['pay-c', ['work:web', 'thread-web-4']]]) {
    w.search.type(query);
    assert.deepEqual(rowIds(w.tree()), ids, query);
  }
});

test('the query stays across tabs and filters PRs by number, repo and title, and what waits by title and subject', async () => {
  const w = await openWindow(searchBoard());
  w.search.type('1234');
  w.press('tab-work');
  w.press('tab-prs');
  assert.deepEqual(rowIds(w.tree()), ['pr-acme/web-1234']);
  assert.match(text(w.tree()), /Prêt à merger/);
  assert.doesNotMatch(text(w.tree()), /À reviewer|En attente|autres dans fleet topo|one repo unread/);
  w.press('tab-yours');
  assert.deepEqual(rowIds(w.tree()), ['yours-acme/web-1234']);
  assert.equal(text(find(w.tree(), 'tab-yours')), 'À toi (5)', 'the tab counts everything that waits');
  w.search.type('checkout');
  assert.deepEqual(rowIds(w.tree()), ['question-q1', 'yours-acme/web-1290'], 'a question by its title, a review by its title');
  w.search.type('SHIP');
  assert.deepEqual(rowIds(w.tree()), ['question-q1'], 'a question by its subject');
  w.press('tab-prs');
  assert.deepEqual(rowIds(w.tree()), ['no-match']);
  w.search.type('acme/web');
  assert.deepEqual(rowIds(w.tree()), ['pr-acme/web-1290', 'pr-acme/web-1234', 'pr-acme/web-88'], 'by repo, without the cut line');
});

test('Esc clears a query and keeps the window, then a second Esc closes it', async () => {
  const w = await openWindow(searchBoard());
  const key = event => find(w.tree(), 'window').attrs.on_key_down[0](event, w.cx);
  w.search.type('1234');
  key({ key: 'a' });
  assert.equal(w.search.value(), '1234');
  key({ key: 'escape' });
  assert.equal(w.search.value(), '');
  assert.deepEqual(w.closed, []);
  assert.ok(find(w.tree(), 'question-q1'), 'every row is back');
  key({ key: 'escape' });
  assert.deepEqual(w.closed, ['o1']);
});

test('a query that matches nothing leaves one line in every tab', async () => {
  const w = await openWindow(searchBoard());
  w.search.type('zzz');
  for (const tab of ['tab-yours', 'tab-prs', 'tab-work']) {
    w.press(tab);
    assert.equal(bodyKids(w).length, 1, tab);
    assert.equal(text(bodyKids(w)), 'Aucun résultat.', tab);
  }
  const empty = await openWindow(data());
  empty.search.type('zzz');
  for (const tab of ['tab-yours', 'tab-prs', 'tab-work']) {
    empty.press(tab);
    assert.equal(text(bodyKids(empty)), 'Aucun résultat.', `${tab} with nothing to show`);
  }
});

test('an empty or blank query renders every tab as without a search', async () => {
  const w = await openWindow(searchBoard());
  const tabs = {};
  for (const tab of ['tab-yours', 'tab-prs', 'tab-work']) { w.press(tab); tabs[tab] = text(bodyKids(w)); }
  assert.match(tabs['tab-prs'], /3 autres dans fleet topo.*one repo unread/);
  w.search.type('web');
  for (const query of ['  ', '']) {
    w.search.type(query);
    for (const tab of ['tab-yours', 'tab-prs', 'tab-work']) {
      w.press(tab);
      assert.equal(text(bodyKids(w)), tabs[tab], `${tab} with ${JSON.stringify(query)}`);
    }
    assert.equal(find(w.tree(), 'thread-web-0'), undefined, 'the project folds again');
  }
});

test('the reply field and the search field keep their own text', async () => {
  const w = await openWindow(searchBoard());
  const [reply] = w.replies();
  reply.type('ship it');
  assert.equal(w.search.value(), '');
  assert.ok(find(w.tree(), 'yours-acme/web-1234'), 'a reply filters nothing');
  w.search.type('checkout');
  find(w.tree(), 'window').attrs.on_key_down[0]({ key: 'escape' }, w.cx);
  assert.equal(reply.value(), 'ship it');
  assert.equal(w.search.value(), '');
});

test('a read while a query is set keeps the query and filters the new rows', async () => {
  const w = await openWindow(searchBoard());
  w.press('tab-work');
  w.search.type('pay');
  await w.reread(searchBoard(searchMember('pay-later', 'api'), searchMember('later', 'api')));
  assert.equal(w.search.value(), 'pay');
  assert.deepEqual(rowIds(w.tree()), ['work:web', 'thread-web-4', 'work:api', 'thread-pay-later']);
});

test('a thread the query hides closes its done or abandoned choice', async () => {
  const terminals = [{ address: '4', state: 'live', labels: { 'fleet.thread': 't1' } }];
  const w = await workWindow(workBoard(['t1', 'working'], ['t2', 'working']), { terminals });
  find(w.tree(), 'thread-t1').attrs.on_hover[0](true, w.cx);
  w.press('resolve-t1');
  w.search.type('t1');
  assert.ok(find(w.tree(), 'resolve-t1-done'), 'a query that keeps the thread keeps the choice');
  w.search.type('t2');
  assert.equal(find(w.tree(), 'thread-t1'), undefined);
  w.search.type('');
  assert.ok(find(w.tree(), 'thread-t1'));
  assert.equal(find(w.tree(), 'resolve-t1-done'), undefined);
  assert.deepEqual(w.verbs(), []);
});

test('the focus command gives the keyboard to the search field', async () => {
  const { loops, inputs, handle, cx } = fixture({ overlay: 'o1' }, new Map(), { next: ['board', 'focus'] });
  loops[0](cx);
  await turn();
  assert.equal(inputs[0].focused, 2);
  assert.equal(handle.focused, 0);
});

test('the window says when the board cannot be read or is old', async () => {
  const cold = await openWindow({ ok: false, error: 'down' });
  assert.match(text(cold.tree()), /fleet illisible/);
  const w = await openWindow(asks(question()));
  w.app.lastGood -= 31_000;
  assert.match(text(find(w.tree(), 'window-stale')), /fleet pas à jour/);
  assert.ok(find(w.tree(), 'question-q1'));
});

test('space PR tooltips and flagged marks join board members by thread id, survive a warm failure and hide on a stale board', async () => {
  const clock = { now: 100_000 };
  let broken = false;
  const flagged = () => ({ ...prBoard(), prs: { total: 1, read: 1, forYou: 1, notes: [], groups: [{ key: 'merge', title: 'To merge', count: 1, forYou: 1, items: [{ repo: 'acme/canopy', number: 12, title: 'x', fact: 'y', forYou: true }] }] } });
  const host = { ...spacesHost(), ...pollingHost(clock, async () => broken ? reply({ ok: false, error: 'timeout' }) : reply(flagged())) };
  host.terminals = host.terminals.filter(terminal => terminal.labels['fleet.state'] !== 'needs you');
  const copy = fixture({ view: 'spaces' }, new Map(), host);
  const tip = () => find(copy.app.render(copy.cx), 'space-name-explore').attrs.tooltip[0];
  const mark = () => find(copy.app.render(copy.cx), 'space-status-explore').attrs.tooltip?.[0];
  assert.equal(tip(), 'canopy/explore');
  assert.notEqual(mark(), 'needs you');
  await poll(copy);
  assert.equal(tip(), 'canopy/explore · #12 open');
  assert.equal(mark(), 'needs you');
  assert.equal(text(find(copy.app.render(copy.cx), 'space-pr-explore')), '#12', 'the row tail names the PR');
  assert.equal(find(copy.app.render(copy.cx), 'space-pr-custom'), undefined);
  assert.equal(find(copy.app.render(copy.cx), 'space-name-custom').attrs.tooltip[0], 'canopy/My notes');
  broken = true; clock.now += 10_000;
  await poll(copy);
  assert.equal(tip(), 'canopy/explore · #12 open');
  clock.now += 30_000;
  await poll(copy);
  assert.equal(copy.app.stale(), true);
  assert.equal(tip(), 'canopy/explore');
  assert.equal(find(copy.app.render(copy.cx), 'space-pr-explore'), undefined, 'a stale board shows no PR');
  assert.notEqual(mark(), 'needs you', 'a stale board no longer flags the thread');
  broken = false; clock.now += 5_000;
  await poll(copy);
  assert.equal(tip(), 'canopy/explore · #12 open');
});

test('the spaces view draws every space without config and on a cold board error', async () => {
  const fresh = fixture({ view: 'spaces' }, new Map(), spacesHost());
  const expected = spaceOrder(fresh.app.render(fresh.cx), spacesHost());
  for (const board of [null, async () => reply({ ok: false, error: 'down', detail: 'connect ENOENT /s' })]) {
    const clock = { now: 100_000 };
    const polling = pollingHost(clock, board ?? (async () => reply(prBoard())));
    const host = { ...spacesHost(), ...polling, readTextFile: board ? polling.readTextFile : async () => null };
    const copy = fixture({ view: 'spaces' }, new Map(), host);
    await poll(copy);
    assert.equal(copy.app.config === null, !board);
    if (board) assert.equal(copy.app.data.error, 'down');
    const tree = copy.app.render(copy.cx);
    assert.deepEqual(spaceOrder(tree, host), expected);
    assert.equal(nodes(tree).some(n => n.attrs.id?.[0]?.startsWith('pr-space-')), false);
  }
});

test('space rows select, open the native space menu and the header creates a space', () => {
  const host = spacesHost();
  const { app, cx, commands, overlays } = fixture({ view: 'spaces' }, new Map(), host);
  app.folds['space-group:others'] = false;
  const tree = app.render(cx);
  click(tree, 'space-explore', cx);
  const [button, open] = find(tree, 'space-zeta').attrs.on_mouse_down;
  assert.equal(button, 'right');
  open({}, cx);
  click(tree, 'space-new', cx);
  const cell = find(tree, 'space-mixed');
  assert.equal(cell.attrs.accessibility_label[0], 'Select canopy/old');
  cell.attrs.on_key_down[0]({ key: 'enter' }, cx);
  assert.deepEqual(commands, [['space.select', { id: 'explore' }], ['space.new'], ['space.select', { id: 'mixed' }]]);
  assert.deepEqual(overlays, [{ mod: 'menu', kind: 'popup', width: 200, height: 260, props: { tab: 'space', target: { id: 'zeta' } } }]);
});

test('space groups fold, persist the fold and the rail keeps every space in compact cells', () => {
  const host = spacesHost();
  const first = fixture({ view: 'spaces' }, new Map(), host);
  click(first.app.render(first.cx), 'heading-space-group:project:canopy', first.cx);
  const folded = first.app.render(first.cx);
  assert.ok(find(folded, 'heading-space-group:project:canopy'));
  for (const id of ['canopy', 'explore', 'custom', 'mixed', 'gone']) assert.equal(find(folded, `space-${id}`), undefined);
  assert.ok(find(folded, 'space-chief'));
  const reopened = fixture({ view: 'spaces' }, new Map(), { ...host, storage: first.storage });
  assert.equal(find(reopened.app.render(reopened.cx), 'space-explore'), undefined);
  const rail = fixture({ view: 'spaces' }, new Map(), { ...host, layout: RAIL, storage: first.storage });
  const cells = rail.app.render(rail.cx);
  assert.equal(nodes(cells).some(n => n.attrs.id?.[0]?.startsWith('heading-')), false);
  assert.equal(nodes(cells).some(n => n.attrs.id?.[0]?.startsWith('space-name-')), false);
  assert.deepEqual(spaceOrder(cells, host), ['chief', 'explore', 'custom', 'mixed', 'gone', 'zeta', 'canopy', 'remote', 'plain', 'away'].map(id => `space-${id}`), 'T12: one cell per space, folds ignored');
  assert.equal(find(cells, 'space-explore').attrs.tooltip[0], 'canopy/explore');
  assert.doesNotMatch(text(cells), /Spaces/);
  assert.equal(first.storage.get('folds'), JSON.stringify({ 'space-group:project:canopy': true }));
});

test('the copy renames spaces and raises the toast, and its command loop only takes focus', async () => {
  const proposal = { ...data([{ stage: 'needs', topics: [{ ...topic('proposal'), decisions: [{ kind: 'proposal', id: 'p' }] }] }]), at: new Date(100_000).toISOString() };
  const unnamed = { spaces: [{ id: 'discussion', machine: null, named: false, name: 'thread-id', tabs: [] }], terminals: [fleetTerminal('discussion', 'fleet:canopy/explore')] };
  const clock = { now: 100_000 };
  let snapshot = data();
  const copy = fixture({ view: 'spaces' }, new Map(), { ...unnamed, ...pollingHost(clock, async () => reply(snapshot)), next: ['board', 'answer', 'focus'] });
  await poll(copy);
  snapshot = proposal; clock.now += 5_000;
  await poll(copy);
  copy.loops[0](copy.cx);
  await turn();
  assert.deepEqual(copy.commands, [['space.rename', { id: 'discussion', name: 'canopy/explore' }]]);
  assert.deepEqual(copy.notices.map(n => n.level), ['warning'], 'the new proposal raises one toast');
  assert.equal(copy.notices[0].action, undefined);
  assert.equal(copy.handle.focused, 1);
  assert.equal(copy.overlays.length, 0);
  assert.equal(copy.executions.length, 2, 'only the two board reads execute');
  for (const [command, args] of copy.executions) {
    assert.equal(command, '/usr/bin/env');
    assert.deepEqual([...args.slice(-3)], ['/fake/fleet', 'topo', '--json']);
  }
});

test('a refresh renames spaces through the shared read and settles twice-seen names once', async () => {
  const space = { id: 'discussion', machine: null, named: false, name: 'thread-id', tabs: [] };
  const host = { spaces: [space], terminals: [fleetTerminal('discussion', 'fleet:canopy/explore')], ...pollingHost({ now: 100_000 }, async () => reply(data())) };
  const copy = fixture({}, new Map(), host);
  await poll(copy);
  await poll(copy);
  assert.deepEqual(copy.commands, [['space.rename', { id: 'discussion', name: 'canopy/explore' }]]);
});

const trustItem = id => ({ kind: 'trust', id });
const trustSnapshot = (items, at) => ({ ...data([{ stage: 'needs', topics: [{ ...topic('p1'), decisions: items.map(trustItem) }] }]), at: new Date(at).toISOString() });

test('the toast names fleet topo, the CLI verbs and one shell line per new trust item, without an action', async () => {
  const clock = { now: 100_000 };
  let snapshot = trustSnapshot([], 100_000);
  const copy = fixture({}, new Map(), pollingHost(clock, async () => reply(snapshot)));
  await poll(copy);
  assert.equal(copy.notices.length, 0, 'the first sighting only seeds the cache');
  snapshot = trustSnapshot(['/r/client files', "/r/it's", '/r/plain-1.x'], 105_000);
  clock.now += 5_000;
  await poll(copy);
  assert.equal(copy.notices.length, 1);
  const [notice] = copy.notices;
  assert.equal(notice.action, undefined);
  assert.equal(notice.level, 'warning');
  const lines = notice.body.split('\n');
  assert.match(lines[0], /^3 new actions need you\. See fleet topo; act with fleet approve, reject or settle\.$/);
  assert.deepEqual(lines.slice(1), [
    "trust p1: cd '/r/client files' && claude, accept once",
    "trust p1: cd '/r/it'\\''s' && claude, accept once",
    'trust p1: cd /r/plain-1.x && claude, accept once',
  ]);
});

test('shellWord leaves safe paths bare, quotes the rest and escapes control and format characters losslessly', () => {
  const { shellWord } = fixture().context;
  assert.equal(shellWord('/r/plain-1.x'), '/r/plain-1.x');
  assert.equal(shellWord('/r/client files'), "'/r/client files'");
  assert.equal(shellWord("/r/it's"), "'/r/it'\\''s'");
  assert.equal(shellWord(''), "''");
  assert.equal(shellWord("/r/a\tb\n\u202ec\\d'e"), String.raw`$'/r/a\011b\012\342\200\256c\\d\'e'`);
  for (const path of ['/r/a\tb', '/r/a\nb\r', '/r/\u001b[31mred', '/r/\u202egpj.exe', '/r/zero\u200bwidth\ufeff', "/r/back\\slash 'quote'\t$HOME `x`", '/r/\u0085next\u007f']) {
    const word = shellWord(path);
    assert.doesNotMatch(word, /[\p{Cc}\p{Cf}]/u, word);
    assert.equal(execFileSync('bash', ['-c', `printf %s ${word}`], { encoding: 'utf8' }), path, word);
  }
});

test('space marks follow the layout choice: a color dot, or a letter that stays legible on its fill', () => {
  const theme = { ansi6: '#teal', ansi3: '#orange', accent: '#accent' };
  const mark = (colors, options, layout = SIDEBAR) => {
    const host = spacesHost({ theme, options, layout });
    const { app, cx } = fixture({ view: 'spaces' }, new Map(colors ? [['space.colors', colors]] : []), host);
    return nodes(find(app.render(cx), 'space-chief')).find((node) => node.attrs.bg && node.attrs.size);
  };
  assert.equal(mark().attrs.bg[0], '#teal', 'the default color is the theme teal');
  assert.deepEqual(mark().attrs.size, [9]);
  assert.equal(mark({ chief: 'ansi3' }).attrs.bg[0], '#orange');
  assert.equal(mark({ chief: '#123456' }).attrs.bg[0], '#123456');
  const rail = mark({ chief: 'ansi3' }, {}, RAIL);
  assert.deepEqual([rail.attrs.size[0], rail.attrs.opacity[0]], [12, 1], 'the rail draws a larger dot, full for the active space');
  const letter = (colors) => {
    const node = mark(colors, { space_marks: 'letter' });
    return [node.attrs.bg[0], node.attrs.text_color[0], text(node)];
  };
  assert.deepEqual(letter(), ['#1b8a7e', '#ffffff', 'C'], 'white on the strong teal');
  assert.deepEqual(letter({ chief: 'ansi3' }), ['#c8653a', '#ffffff', 'C']);
  assert.deepEqual(letter({ chief: '#f0e6c8' }), ['#f0e6c8', '#1b1b1b', 'C'], 'dark initials on a light custom fill');
  assert.deepEqual(letter({ chief: '#1f2430' }), ['#1f2430', '#ffffff', 'C'], 'white initials on a dark custom fill');
});

test('the Spaces heading counts what waits on you and opens the window', () => {
  const host = spacesHost({ theme: { blocked: '#blocked' } });
  const { app, cx, commands } = fixture({ view: 'spaces' }, new Map(), host);
  assert.equal(find(app.render(cx), 'spaces-waiting'), undefined, 'no board, no count');
  ready(app, { ...data(), prs: { forYou: 2, notes: [], groups: [], requests: [REQUEST] } });
  const tree = app.render(cx);
  const waiting = find(tree, 'spaces-waiting');
  assert.equal(text(waiting), '3 à toi');
  assert.equal(waiting.attrs.text_color[0], '#blocked');
  assert.match(waiting.attrs.tooltip[0], /PR/);
  click(tree, 'spaces-waiting', cx);
  assert.deepEqual(commands, [['mod.open', { name: 'fleet' }]]);
  const rail = fixture({ view: 'spaces' }, new Map(), { ...host, layout: RAIL });
  ready(rail.app, app.data);
  assert.equal(find(rail.app.render(rail.cx), 'spaces-waiting'), undefined, 'the rail has no heading');
});

test('on macOS the sidebar keeps Herdr search field above the spaces, unless the window is full screen or a rail', () => {
  const search = (window, layout = SIDEBAR) => {
    const { app, cx, commands } = fixture({ view: 'spaces' }, new Map(), spacesHost({ window, layout }));
    const tree = app.render(cx);
    const field = find(tree, 'space-search');
    if (field) click(tree, 'space-search', cx);
    return field ? [text(field).trim(), commands] : null;
  };
  assert.deepEqual(search({ platform: 'macos', fullscreen: false }), ['Search or run', [['app.palette']]]);
  assert.equal(search({ platform: 'macos', fullscreen: true }), null);
  assert.equal(search({ platform: 'macos', fullscreen: false }, RAIL), null);
  assert.equal(search({ platform: 'linux', fullscreen: false }), null);
  assert.equal(search(null), null, 'an older app without window() keeps the plain list');
});

const feed = () => JSON.parse(readFileSync(new URL('../crates/fleet/tests/fixtures/board-feed.json', import.meta.url), 'utf8'));

test('the board feed the daemon side pins in a fixture reads as a supported board', async () => {
  const board = feed();
  assert.equal(board.version, 1);
  const w = await openWindow(board);
  assert.equal(w.app.data.ok, true);
  assert.equal(w.app.data.version, 1);
  assert.doesNotMatch(text(w.tree()), /fleet illisible|pas le même format/);
  assert.ok(find(w.tree(), 'question-Q1'));
});

test('a board of another format says so, cold and after a good read', async () => {
  for (const version of [undefined, 2]) {
    const other = { ...feed(), version };
    const cold = await openWindow(other);
    assert.equal(cold.app.data.ok, false);
    assert.equal(cold.app.data.error, 'format');
    assert.match(text(cold.tree()), /pas le même format de board/);
    const warm = await openWindow(feed());
    assert.equal(warm.app.data.ok, true);
    await warm.reread(other);
    assert.equal(warm.app.data.error, 'format');
    assert.match(text(warm.tree()), /pas le même format de board/);
    warm.state.board = { ok: false, error: 'down' };
    await warm.reread({ ok: false, error: 'down' });
    assert.equal(warm.app.data.error, 'format', 'a read error keeps the format message');
    await warm.reread(feed());
    assert.equal(warm.app.data.ok, true);
  }
});
