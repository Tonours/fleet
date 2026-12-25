import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  observedAgents,
  revalidateAgentRef,
  safeAgentName,
  threadLinks,
  validateWorkResult,
  validateWorkTimestamp,
} from '../src/agents.ts';

const now = Date.parse('2026-12-15T10:00:00Z');
const at = new Date(now).toISOString();

function makeBoard(overrides = {}) {
  return {
    at,
    paused: false,
    daemon: { pid: 4242, startedAt: '2026-12-15T09:00:00Z' },
    sources: [{ name: 'GitHub', stale: false, readAt: at }],
    needsYou: {
      questions: { items: [], more: 0 },
      proposals: { items: [], more: 0 },
      unknown: { items: [], more: 0 },
      blocked: { items: [], more: 0 },
      trust: { items: [], more: 0 },
    },
    threads: { items: [], more: 0 },
    prs: { total: 0, read: 0, requests: [], groups: [] },
    desktop: {
      version: 1,
      feed: {
        version: 1,
        cursor: { epoch: 'ep-1', seq: 1, witness: null },
        reset: false,
        truncated: false,
        older: false,
        newer: false,
        first: 1,
        last: 1,
        events: [],
        links: {},
      },
      history: { version: 1, epoch: 'ep-1', reset: false, items: [], next: null, total: 0 },
      missions: [],
      agents: [],
      others: [],
      moreLive: 0,
      moreWork: 0,
      hidden: 0,
      requestsMore: 0,
      watch: [],
      watchMore: 0,
      watchError: false,
      ...overrides,
    },
  };
}

function makeMember(overrides = {}) {
  return {
    id: 't0',
    slug: 'suivi-portail',
    project: 'Portail',
    state: 'working',
    stage: 'progress',
    fact: 'Tests API',
    note: null,
    session: 's0',
    generation: '1'.repeat(64),
    wake: null,
    pane: { agent: 'Iris', harness: 'Codex', state: 'working' },
    activity: null,
    work: null,
    success: null,
    pr: null,
    ...overrides,
  };
}

test('G6 · keeps mission members, desktop.others and catalogue entries strictly separate with zero proof borrowing', () => {
  const board = makeBoard({
    missions: [
      {
        id: 'm1',
        name: 'Suivi Portail',
        fact: 'En cours',
        decisions: [],
        success: {
          source: 'ci',
          reference: 'family-only',
          revision: 'fffffff1111111',
          label: 'CI famille',
          completed: now - 30000,
          observed: now - 20000,
        },
        members: [
          makeMember({
            id: 't1',
            session: 's1',
            generation: 'a'.repeat(64),
            pane: { agent: 'Iris', harness: 'Codex', state: 'unreadable' },
            work: { phase: 'tests', nextStep: 'Vérifier paiement', observed: now - 60000, dependencies: [], correction: null },
            pr: { number: 81, state: 'OPEN', url: 'https://github.com/atelier/portail/pull/81' },
            success: null,
          }),
        ],
      },
    ],
    agents: [
      { name: 'Iris', project: 'Portail', state: 'running', fact: 'ran 4m ago · running' },
      { name: 'Iris', project: null, state: 'running', fact: 'ran 2m ago · one-shot' },
    ],
    others: [
      { session: 'raw-session-secret-77', name: 'Iris', state: 'blocked' },
      { session: 'raw-session-secret-88', name: '/Users/tonours/private/repo', state: 'working' },
    ],
  });

  const view = observedAgents(board, { offline: false, target: 'local', connection: '{"pid":4242}' });
  assert.equal(view.items.length, 5);

  const member = view.items.find((x) => x.source === 'member');
  assert.ok(member);
  assert.equal(member.livePositive, false, 'unreadable pane must never get a green dot');
  assert.doesNotMatch(member.statusLabel, /En cours/i);
  assert.equal(member.pull?.number, 81);
  assert.equal(member.verifiedResult, null, 'must never borrow mission.success for a member');
  assert.equal(member.route, 'detail');

  const catalogues = view.items.filter((x) => x.source === 'catalogue');
  assert.equal(catalogues.length, 2);
  for (const cat of catalogues) {
    assert.equal(cat.pull, null, 'catalogue entry must never borrow mission PR');
    assert.equal(cat.route, 'section', 'catalogue entry has no execution identity');
    assert.equal(cat.exactRef, null);
  }
  assert.equal(catalogues.find((c) => c.project === null)?.project, null, 'null project stays null');

  const others = view.items.filter((x) => x.source === 'other');
  assert.equal(others.length, 2);
  for (const other of others) {
    assert.equal(other.project, null, 'unattached pane must never invent a project');
    assert.equal(other.pull, null);
    assert.equal(other.route, 'section');
    assert.equal(JSON.stringify(other).includes('raw-session-secret'), false, 'raw session never leaked');
  }
  assert.equal(others.some((o) => o.name.includes('/Users/')), false, 'raw path name must be sanitized');
  assert.equal(safeAgentName('/Users/tonours/secret'), null);
  assert.equal(safeAgentName('Iris'), 'Iris');
});

test('an agent keeps its key when another one leaves, and two alike have two keys', () => {
  const [first, second, third] = ['t1', 't2', 't3'].map((id) => makeMember({ id, slug: id, session: id, generation: id.at(-1).repeat(64) }));
  const pane = (name) => ({ session: name, name, state: 'working' });
  const entry = (name) => ({ name, project: 'Portail', state: 'running', fact: 'ran 4m ago · running' });
  const read = (members, others, agents) => {
    const board = makeBoard({ missions: [{ id: 'm1', name: 'Portail', fact: '', decisions: [], members }], others, agents });
    return observedAgents(board, { offline: false, target: 'local', connection: '{"pid":4242}' }).items.map(({ key }) => key);
  };
  const before = read([first, second, third], ['Alix', 'Nora', 'Nora'].map(pane), ['Iris', 'Lou'].map(entry));
  assert.equal(new Set(before).size, 8);
  const after = read([second, third], ['Nora', 'Nora'].map(pane), [entry('Lou')]);
  assert.equal(after.length, 5);
  for (const key of after) assert.ok(before.includes(key), key);

  /** Two files of the configuration can read the same once their names are cleaned. */
  const [iris, twin] = read([], [], ['Iris', 'Iris '].map(entry));
  assert.notEqual(iris, twin);
  assert.deepEqual(read([], [], [entry('Iris ')]), [twin]);
});

test('G6 · preserves two same-project Iris homonyms with distinct keys, discriminators and proofs', () => {
  const board = makeBoard({
    missions: [
      {
        id: 'm1',
        name: 'Suivi Portail',
        fact: '',
        decisions: [],
        members: [
          makeMember({
            id: 't1',
            slug: 'suivi-app',
            project: 'Portail',
            session: 's1',
            generation: '1'.repeat(64),
            pr: { number: 81, state: 'OPEN', url: 'https://github.com/atelier/portail/pull/81' },
          }),
          makeMember({
            id: 't2',
            slug: 'suivi-docs',
            project: 'Portail',
            session: 's2',
            generation: '2'.repeat(64),
            state: 'blocked',
            pane: { agent: 'Iris', harness: 'Claude', state: 'blocked' },
            work: {
              phase: 'waiting',
              nextStep: 'Attendre la validation',
              observed: now - 120000,
              dependencies: [
                { kind: 'external', target: 'Équipe Docs', reason: 'Validation des traductions', since: now - 240000, failed: false },
              ],
              correction: null,
            },
            pr: { number: 82, state: 'OPEN', url: 'https://github.com/atelier/portail/pull/82' },
          }),
        ],
      },
    ],
  });

  const view = observedAgents(board, { offline: false, target: 'local', connection: '{"pid":4242}' });
  assert.equal(view.items.length, 2);
  assert.notEqual(view.items[0].key, view.items[1].key);
  assert.deepEqual(
    view.items.map((x) => x.pull?.number).sort(),
    [81, 82],
  );
  for (const item of view.items) {
    assert.ok(item.discriminator, 'same-name same-project homonyms must have a visible discriminator');
  }
  const blocked = view.items.find((x) => x.pull?.number === 82);
  assert.equal(blocked?.livePositive, false);
  assert.equal(blocked?.dependencies.length, 1);
  assert.match(blocked?.dependencies[0].label ?? '', /Équipe Docs/);
});

test('G6 · never gives a green dot or live "En cours" on non-working, degraded, offline or paused states', () => {
  for (const paneState of ['idle', 'blocked', 'done', 'unknown', 'gone', 'unreadable']) {
    const board = makeBoard({
      missions: [
        {
          id: 'm1',
          name: 'Portail',
          fact: '',
          decisions: [],
          members: [makeMember({ pane: { agent: 'Iris', harness: 'Codex', state: paneState } })],
        },
      ],
    });
    const view = observedAgents(board, { offline: false, target: 'local', connection: '{"pid":4242}' });
    assert.equal(view.items.length, 1, paneState);
    assert.equal(view.items[0].livePositive, false, `${paneState} must not be livePositive`);
    assert.doesNotMatch(view.items[0].statusLabel, /En cours/i, `${paneState} must not say En cours`);
  }

  // Offline and paused turn even a working pane non-live.
  for (const [offline, paused] of [[true, false], [false, true]]) {
    const board = makeBoard({
      missions: [{ id: 'm1', name: 'Portail', fact: '', decisions: [], members: [makeMember()] }],
    });
    board.paused = paused;
    const view = observedAgents(board, { offline, target: 'local', connection: offline ? null : '{"pid":4242}' });
    assert.equal(view.items[0].livePositive, false);
    assert.doesNotMatch(view.items[0].statusLabel, /^En cours$/i);
    assert.equal(view.stale, true);
  }
});

test('G6 · validates timestamps and member-owned verified results strictly', () => {
  assert.equal(validateWorkTimestamp(now + 60000, now), null, 'future work timestamp must be rejected');
  assert.equal(validateWorkTimestamp(now - 60000, now), now - 60000);
  assert.equal(validateWorkTimestamp(0, now), null);
  assert.equal(validateWorkTimestamp(NaN, now), null);

  assert.equal(
    validateWorkResult({ source: 'ci', reference: 'ci', revision: 'abc1234', label: 'CI', completed: now - 10, observed: now + 10 }, now),
    null,
    'future observed result rejected',
  );
  assert.equal(
    validateWorkResult({ source: 'ci', reference: 'ci', revision: 'abc1234', label: 'CI', completed: now, observed: now - 10 }, now),
    null,
    'completed > observed rejected',
  );
  const valid = validateWorkResult(
    { source: 'check', reference: 'unit', revision: 'abc1234deadbeef', label: 'Tests unitaires', completed: now - 120000, observed: now - 60000 },
    now,
  );
  assert.ok(valid);
  assert.equal(valid.sourceLabel, 'Contrôle');
  assert.equal(valid.shortRevision, 'abc1234');
  assert.equal(valid.completedAt, now - 120000);
});

test('G6 · revalidates exact detail refs by target, connection, epoch, mission, member, generation and session', () => {
  const board = makeBoard({
    missions: [{ id: 'm1', name: 'Portail', fact: '', decisions: [], members: [makeMember()] }],
  });
  const ctx = { offline: false, target: 'local', connection: '{"pid":4242}' };
  const view = observedAgents(board, ctx);
  const ref = view.items[0].exactRef;
  assert.ok(ref);

  assert.ok(revalidateAgentRef(board, ref, ctx), 'matching ref validates');
  assert.equal(revalidateAgentRef(board, ref, { ...ctx, target: 'macbook-work' }), null, 'changed target fails');
  assert.equal(revalidateAgentRef(board, ref, { ...ctx, connection: '{"pid":9999}' }), null, 'changed daemon connection fails');

  const changedEpoch = structuredClone(board);
  changedEpoch.desktop.feed.cursor.epoch = 'ep-2';
  assert.equal(revalidateAgentRef(changedEpoch, ref, ctx), null, 'changed epoch fails');

  const changedSession = structuredClone(board);
  changedSession.desktop.missions[0].members[0].session = 's-other';
  assert.equal(revalidateAgentRef(changedSession, ref, ctx), null, 'changed session fails');

  const changedGen = structuredClone(board);
  changedGen.desktop.missions[0].members[0].generation = '9'.repeat(64);
  assert.equal(revalidateAgentRef(changedGen, ref, ctx), null, 'changed generation fails');

  const replacedAgent = structuredClone(board);
  replacedAgent.desktop.missions[0].members[0].pane.agent = 'Nova';
  assert.equal(revalidateAgentRef(replacedAgent, ref, ctx), null, 'replaced agent fails');

  // Missing generation falls back to section-only route, never exactRef.
  const legacy = structuredClone(board);
  legacy.desktop.missions[0].members[0].generation = null;
  const legacyView = observedAgents(legacy, ctx);
  assert.equal(legacyView.items[0].route, 'section');
  assert.equal(legacyView.items[0].exactRef, null);
});

test('G6 · zero observed sessions never claims rest while preserving legacy phrase on fresh empty', () => {
  const empty = makeBoard();
  const freshView = observedAgents(empty, { offline: false, target: 'local', connection: '{"pid":4242}' });
  assert.equal(freshView.items.length, 0);
  assert.match(freshView.emptyNotice, /Aucun agent en cours/);
  assert.match(freshView.emptyNotice, /ne prouve pas le repos/i);

  const offlineView = observedAgents(empty, { offline: true, target: 'local', connection: null });
  assert.match(offlineView.emptyNotice, /ne prouve pas le repos/i);
});

test('G6 · unrecognized thread state and future announcements cannot imply current progress', () => {
  const view = (overrides) => observedAgents(
    makeBoard({ missions: [{ id: 'm', name: 'Portail', members: [makeMember(overrides)] }] }),
    { target: 'local', connection: 'test', offline: false },
  ).items[0];
  assert.equal(view({ state: 'suspended' }).livePositive, false);
  const future = view({ work: { phase: 'review', observed: now + 60000, nextStep: 'Relire la PR' } });
  assert.equal(future.statusLabel, 'En cours', 'only the working terminal is confirmed');
  assert.equal(future.workObservedInvalid, true);
  assert.equal(future.phaseLabel, 'Review', 'keep the unverified report in the detail');
});

test('G6 · an unknown success source must not be relabelled as a verified check', () => {
  const result = { source: 'announcement', reference: 'x', revision: 'abc1234', label: 'OK', observed: now - 1 };
  assert.equal(validateWorkResult(result, now), null);
});

test('G6 · partial observations and sessions without a daemon identity remain dated, never live or exact without identity', () => {
  const board = makeBoard({
    moreLive: 1,
    missions: [{ id: 'm', name: 'Portail', members: [makeMember()] }],
    agents: [{ name: 'Oscar', state: 'running', project: null, fact: '' }],
    others: [{ name: 'secret-pane-id', session: 'secret-pane-id', state: 'working' }],
  });
  const ctx = { target: 'local', connection: null, offline: false };
  const partial = observedAgents(board, ctx);
  assert.equal(partial.partial, true);
  assert.equal(partial.items.some(item => item.livePositive), false);
  assert.equal(partial.items.some(item => item.exactRef), false);
  assert.equal(partial.items.some(item => item.name === 'secret-pane-id'), false);
  board.desktop.moreLive = 0;
  const full = observedAgents(board, { ...ctx, connection: 'test' });
  assert.equal(full.items.filter(item => item.livePositive).length, 3);
  assert.equal(full.items.filter(item => item.exactRef).length, 1);
});

test('A thread can sleep or start without a terminal, but an unreadable terminal is marked', () => {
  for (const [state, label] of [['sleeping', 'En veille'], ['starting', 'Démarrage'], ['working', 'État inconnu']]) {
    const member = makeMember({ state, pane: null, session: null });
    const board = makeBoard({ missions: [{ id: 'm', name: 'Projet', members: [member] }] });
    const status = () => observedAgents(board, { offline: false, target: 'local', connection: 'test', sleeping: true }).items[0];
    assert.equal(status().statusLabel, label);
    assert.equal(status().tone, state === 'working' ? 'warning' : 'muted');
    member.pane = { agent: 'Iris', state: 'unreadable' };
    assert.deepEqual([status().statusLabel, status().tone], ['Terminal illisible', 'warning']);
  }
});

test('A reply names a thread by its unique slug or id, never an ambiguous or unknown one', () => {
  const mission = (id, members) => ({ id, name: id, fact: 'En cours', decisions: [], members });
  const board = makeBoard({
    missions: [
      mission('product', [
        makeMember({ id: 'twydzx2bfm', slug: 'verify-10572', session: 's1' }),
        makeMember({ id: 'tjc9pfjbqm', slug: 'prd-2828', session: 's2', generation: 'e'.repeat(64), state: 'sleeping', pane: null }),
        makeMember({ id: 'tnosession', slug: 'asleep-no-session', session: null, state: 'sleeping', pane: null }),
        makeMember({ id: 'ta', slug: 'shared', session: 's3', generation: 'b'.repeat(64) }),
        makeMember({ id: 'old', slug: 'done-thread', state: 'resolved', stage: 'done' }),
      ]),
      mission('docs', [makeMember({ id: 'tb', slug: 'shared', session: 's4', generation: 'c'.repeat(64) })]),
      mission('other', [makeMember({ id: 'ta-twin', slug: 'ta', session: 's5', generation: 'd'.repeat(64) })]),
    ],
  });
  const ctx = { offline: false, target: 'local', connection: '{"pid":4242}' };
  const find = threadLinks(board, ctx);

  const verify = find('verify-10572');
  assert.equal(verify?.thread?.member, 'twydzx2bfm');
  assert.equal(verify?.route, 'detail');
  assert.equal(find('twydzx2bfm'), verify);
  // A sleeping thread stays openable.
  assert.equal(find('prd-2828')?.thread?.member, 'tjc9pfjbqm');
  assert.equal(find('tjc9pfjbqm')?.thread?.member, 'tjc9pfjbqm');
  // A sleeping thread without an exact detail would open an empty list.
  assert.equal(find('asleep-no-session'), null);
  // Two members share the slug, or a slug equals another member's id.
  assert.equal(find('shared'), null);
  assert.equal(find('ta'), null);
  assert.equal(find('tb')?.thread?.member, 'tb');
  // Unknown or no longer observed.
  assert.equal(find('verify'), null);
  assert.equal(find('done-thread'), null);
  assert.equal(find(''), null);
});

test('The lists hide sleeping threads, but an open discussion still finds its sleeping thread', () => {
  const sleeping = makeMember({ id: 'w2', state: 'sleeping', pane: { agent: 'Nova', state: 'working' } });
  const board = makeBoard({ missions: [{ id: 'm1', name: 'Portail', members: [makeMember(), sleeping] }] });
  const ctx = { offline: false, target: 'local', connection: '{"pid":4242}' };
  assert.deepEqual(observedAgents(board, ctx).items.map(item => item.name), ['Iris']);
  const asleep = observedAgents(board, { ...ctx, sleeping: true }).items.find(item => item.name === 'Nova');
  assert.equal(asleep.statusLabel, 'En veille');
  assert.ok(asleep.exactRef);
  assert.equal(revalidateAgentRef(board, asleep.exactRef, ctx)?.name, 'Nova');
});
