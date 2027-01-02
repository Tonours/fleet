import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  observedAgents,
  revalidateAgentRef,
  safeAgentName,
  threadLinks,
  toldApart,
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
    fact: 'Working',
    base: 'Working',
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

/** The one agent of a mission named by its ticket. */
const observed = (member, offline = false) => observedAgents(
  makeBoard({ missions: [{ id: 'm1', name: 'prd-12-export-csv', decisions: [], members: [makeMember(member)] }] }),
  { offline, target: 'local', connection: 'test' },
).items[0];
/** What an agent announced about itself, a minute ago. */
const announced = (phase, more) => ({ phase, nextStep: '', correction: null, observed: now - 60_000, dependencies: [], ...more });

test('An agent says its present fact first and its terminal second, never its note', () => {
  const note = 'CI au vert, prête à fusionner';
  const stalled = { tool: 'Bash', at: new Date(now - 14 * 60_000).toISOString(), stalled: true };
  const { pane } = makeMember();
  const silence = 'Sans activité depuis 14 min';
  const waits = 'Phase annoncée · En attente';
  for (const [member, present, ...beside] of [
    [{}, 'En cours'],
    [{ base: 'Draft PR #7' }, 'PR en brouillon', 'En cours'],
    [{ base: '#7 · Checks failed', stage: 'checks' }, 'CI en échec', 'En cours'],
    [{ base: '#7 · Checks failed', stage: 'checks', activity: stalled }, 'CI en échec', silence],
    // What it announced or its thread do not hide that it gives no sign.
    [{ base: '#7 · Checks failed', stage: 'checks', activity: stalled, work: announced('waiting') }, 'CI en échec', silence, waits],
    [{ base: 'le chief décide', state: 'blocked', activity: stalled }, silence, 'Fil bloqué'],
    [{ activity: stalled, work: announced('waiting') }, silence, waits],
    [{ base: '#7 · Awaiting review', stage: 'review', activity: stalled }, silence],
    [{ base: 'le chief décide', state: 'blocked' }, 'Attend une décision', 'Fil bloqué'],
    // The question that it asks blocks its thread, and is said once.
    [{ base: 'Answer question', state: 'blocked' }, 'Attend ta réponse'],
    [{ base: '#7 · Checks running', stage: 'checks', pane: { ...pane, state: 'blocked' } }, 'Bloqué'],
    [{ base: '#7 · Ready to merge', stage: 'review', pane: { ...pane, state: 'idle' } }, 'PR prête à fusionner', 'Inactif'],
    [{ base: '#7 · Ready to merge', stage: 'review' }, 'PR prête à fusionner', 'En cours'],
    // An older daemon: the fact with its signals and its note, and no base.
    [{ base: undefined, fact: `#7 · Checks failed · last tool Bash · note: ${note}`, stage: 'checks' }, 'CI en échec', 'En cours'],
  ]) {
    const item = observed({ note, ...member });
    assert.deepEqual([item.present, item.beside], [present, beside]);
    assert.equal(item.silence, member.activity ? silence : null);
    for (const label of beside) assert.match(item.searchText, new RegExp(label));
    assert.doesNotMatch(JSON.stringify(item), /CI au vert/);
    assert.match(item.searchText, new RegExp(present));
  }
  assert.match(observed({ base: 'Answer question', state: 'blocked' }).searchText, /Fil bloqué/);
});

test('An agent at work is what Fleet sees, and the phase that it announced stands beside it, once', () => {
  const terminal = ({ statusLabel, terminalStateLabel, livePositive, tone, sortRank }) =>
    ({ statusLabel, terminalStateLabel, livePositive, tone, sortRank });
  // The daemon keeps an announcement for as long as the session.
  const old = { observed: now - 3 * 86_400_000 };
  for (const [offline, present] of [[false, 'En cours'], [true, 'Actif au relevé']])
    for (const [phase, label] of [['code', 'Code'], ['tests', 'Tests'], ['review', 'Review'], ['waiting', 'En attente']]) {
      const item = observed({ work: announced(phase, old) }, offline);
      const said = 'Phase annoncée · ' + label;
      assert.deepEqual([item.present, item.beside], [present, [said]]);
      assert.match(item.searchText, new RegExp(said));
      assert.deepEqual(terminal(item), terminal(observed({}, offline)), 'its terminal says the same without it');
    }
  const waits = observed({ work: announced('waiting', { nextStep: 'La réponse de Nora' }) });
  assert.equal(waits.nextStep, 'La réponse de Nora');
  // Without a date that holds, no list says it.
  const { present, beside, phaseLabel } = observed({ work: announced('tests', { observed: now + 60_000 }) });
  assert.deepEqual([present, beside, phaseLabel], ['En cours', [], 'Phase annoncée · Tests']);
  // A newer daemon can send a phase that this app does not know.
  assert.deepEqual(observed({ work: announced('deploying') }).beside, []);
});

test('An agent shows its short name, and keeps the whole one for the tooltip, the search and its page', () => {
  const pane = { agent: null, harness: 'Codex', state: 'working' };
  const item = observed({ slug: 'prd-12-export-csv', pane });
  assert.deepEqual([item.name, item.fullName], ['Export csv', 'Export csv · PRD-12']);
  assert.equal(item.exactRef.agentName, 'prd-12-export-csv');
  assert.match(item.searchText, /prd-12-export-csv/);
  // The agent of a terminal can have a name of its own, beside the one of its thread.
  const own = observed({ slug: 'suivi-portail', pane: { ...pane, agent: 'eng-7-nightly-audit' } });
  assert.deepEqual([own.name, own.fullName], ['Nightly audit', 'Nightly audit · ENG-7']);
  for (const words of ['Nightly audit · ENG-7', 'eng-7-nightly-audit', 'suivi-portail']) assert.ok(own.searchText.includes(words), words);
  // The short name leaves nothing out: no tooltip repeats it.
  assert.deepEqual([observed({ slug: 'checkout', pane }).name, observed({ slug: 'checkout', pane }).fullName], ['Checkout', null]);

  const outside = observedAgents(
    makeBoard({
      agents: [{ name: 'eng-7-nightly-audit', project: null, state: 'running', fact: '' }],
      others: [{ session: 's9', name: 'eng-8-tidy-the-old-folders-of-the-archive', state: 'working' }],
    }),
    { offline: false, target: 'local', connection: 'test' },
  ).items;
  assert.deepEqual(outside.map(({ name, fullName }) => [name, fullName]), [
    ['Tidy the old folders of the…', 'Tidy the old folders of the archive · ENG-8'],
    ['Nightly audit', 'Nightly audit · ENG-7'],
  ]);
  for (const [i, words] of [
    [0, 'Tidy the old folders of the archive · ENG-8'],
    [0, 'eng-8-tidy-the-old-folders-of-the-archive'],
    [1, 'Nightly audit · ENG-7'],
    [1, 'eng-7-nightly-audit'],
  ])
    assert.ok(outside[i].searchText.includes(words), words);
});

test('A thread that Linear started has the title of its ticket, and it whole in the details', () => {
  const pane = { agent: null, harness: 'Codex', state: 'working' };
  const mission = {
    id: 'm1', name: 'PRD-2828 Export csv', ticket: { identifier: 'PRD-2828', title: 'Export csv', url: null },
    decisions: [], members: [makeMember({ slug: 'prd-2828', pane })],
  };
  const [item] = observedAgents(makeBoard({ missions: [mission] }), { offline: false, target: 'local', connection: 'test' }).items;
  assert.equal(item.name, 'Export csv');
  assert.deepEqual([item.fullName, item.missionTitle, item.slugTitle], Array(3).fill('Export csv · PRD-2828'));
});

test('The hour of an old reading takes its day, in every sentence that gives it', (t) => {
  const read = () => observedAgents(makeBoard(), { offline: true, target: 'local', connection: null });
  t.mock.timers.enable({ apis: ['Date'], now });
  assert.match(read().staleNotice, /^Dernier relevé de \d\d:\d\d\./);
  t.mock.timers.setTime(now + 86_400_000);
  assert.match(read().staleNotice, /^Dernier relevé du \d+(?:er)? \S+, \d\d:\d\d\./);
});

test('Two agents with one slug each show the title of their own PR', () => {
  const held = (id, project, title) => makeMember({
    id, project, slug: 'api-12-ci', pane: { agent: null, harness: 'Codex', state: 'working' },
    pr: { number: 12, title, state: 'OPEN', url: `https://github.com/${project}/api/pull/12` },
  });
  const members = [held('t1', 'first', 'fix: retry the export'), held('t2', 'second', 'fix: close the menu')];
  const { items } = observedAgents(
    makeBoard({ missions: members.map((member) => ({ id: member.id, name: member.slug, decisions: [], members: [member] })) }),
    { offline: false, target: 'local', connection: 'test' },
  );
  assert.deepEqual(items.map((item) => item.name).sort(), ['Close the menu', 'Retry the export']);
});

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

test('The list leaves out an agent of the catalogue that never ran, or whose last run went well', () => {
  const agents = ['none', 'ok', 'error', 'running', 'paused'].map((state) => ({ name: state, project: null, state, fact: '' }));
  const { items } = observedAgents(makeBoard({ agents }), { offline: false, target: 'local', connection: 'test' });
  assert.deepEqual(items.map(({ name, present }) => `${name} · ${present}`).sort(), [
    'Error · Dernier passage en échec', 'Paused · État inconnu', 'Running · Exécution en cours',
  ]);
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
  const twins = ['Iris', 'Iris '].map(entry);
  assert.deepEqual(new Set(twins.flatMap((one) => read([], [], [one]))), new Set(read([], [], twins)));
  assert.equal(new Set(read([], [], twins)).size, 2);
});

test('an agent keeps its key when the one that read the same leaves and its name is short again', () => {
  const read = (members) => {
    const board = makeBoard({
      missions: [{ id: 'm1', name: 'Portail', fact: '', decisions: [], members }],
      others: [{ session: 's1', name: 'eng-8-export', state: 'working' }],
      agents: [{ name: 'eng-9-audit', project: 'Portail', state: 'running', fact: 'ran 4m ago · running' }],
    });
    const { items } = observedAgents(board, { offline: false, target: 'local', connection: '{"pid":4242}' });
    return items.filter(({ source }) => source !== 'member');
  };
  const before = read([makeMember({ id: 't1', slug: 'eng-6-export' }), makeMember({ id: 't2', slug: 'eng-7-audit' })]);
  const after = read([]);
  assert.deepEqual(before.map(({ name }) => name), ['Export · ENG-8', 'Audit · ENG-9']);
  assert.deepEqual(after.map(({ name }) => name), ['Export', 'Audit']);
  assert.deepEqual(after.map(({ key }) => key), before.map(({ key }) => key));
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
  assert.equal(future.phaseLabel, 'Phase annoncée · Review', 'keep the unverified report in the detail');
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

test('A late source says nothing against an agent at work, whose terminal was just read', () => {
  const board = makeBoard({ missions: [{ id: 'm', name: 'Portail', members: [makeMember()] }] });
  board.sources = [{ name: 'github', stale: true, readAt: at }];
  const roster = observedAgents(board, { target: 'local', connection: 'test', offline: false });
  assert.equal(roster.partial, true);
  assert.equal(roster.items[0].present, 'En cours');
  assert.equal(roster.items[0].livePositive, true);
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
        makeMember({ id: 'old', slug: 'done-thread', state: 'resolved', stage: 'done', session: null, privateRoot: 'parent' }),
        makeMember({ id: 'older', slug: 'done-no-parent', state: 'resolved', stage: 'done', session: null }),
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
  assert.equal(find('done-thread')?.thread?.member, 'old');
  assert.equal(find('done-thread')?.finished, true);
  // A sleeping thread without an exact detail would open an empty list.
  assert.equal(find('asleep-no-session'), null);
  assert.equal(find('done-no-parent'), null);
  // Two members share the slug, or a slug equals another member's id.
  assert.equal(find('shared'), null);
  assert.equal(find('ta'), null);
  assert.equal(find('tb')?.thread?.member, 'tb');
  // Unknown or no longer observed.
  assert.equal(find('verify'), null);
  assert.equal(find(''), null);
});

test('An open agent can fall asleep, wake and finish, and is never replaced by another one', () => {
  /** Fleet sends a session and a pane only while the agent is awake. */
  const awake = (session, agent = 'Iris') => ({ state: 'working', session, pane: { agent, harness: 'codex', state: 'working' } });
  const asleep = { state: 'sleeping', session: null, pane: null };
  const over = { state: 'resolved', stage: 'done', session: null, pane: null };
  const reading = (member, mission = 'm1') =>
    makeBoard({ missions: [{ id: mission, name: 'Portail', members: [makeMember({ privateRoot: 'parent', ...member })] }] });
  const ctx = { offline: false, target: 'local', connection: '{"pid":4242}' };
  const opened = (member) => observedAgents(reading(member), { ...ctx, sleeping: true, finished: true }).items[0].exactRef;
  /** The reference that the page holds after this reading, or null when it closes. */
  const holds = (ref, ...next) => revalidateAgentRef(reading(...next), ref, ctx)?.exactRef ?? null;

  assert.deepEqual(holds(opened(awake('s1')), asleep), opened(asleep), 'falls asleep');
  assert.deepEqual(holds(opened(asleep), asleep), opened(asleep), 'sleeps on');
  const woken = holds(opened(asleep), awake('s2', 'Nova'));
  assert.deepEqual(woken, opened(awake('s2', 'Nova')), 'wakes with a new session and its name');
  assert.deepEqual(holds(woken, awake('s2', 'Nova')), woken, 'works on');

  assert.equal(holds(woken, awake('s3', 'Nova')), null, 'another session in one reading');
  assert.equal(holds(woken, awake('s2', 'Iris')), null, 'another name in one reading');
  const sessionless = { state: 'working', session: null, pane: null };
  assert.equal(holds(opened(awake('s1')), sessionless), null, 'working without a session never bridges s1 to s2');
  assert.deepEqual(holds(opened(sessionless), sessionless), opened(sessionless), 'session-less working stays valid');
  assert.equal(holds(opened(sessionless), awake('s2')), null, 'session-less working never accepts a new session');
  assert.equal(holds(opened(asleep), sessionless), null, 'sleeping never wakes without a session');
  for (const [from, to, when] of [
    [awake('s1'), asleep, 'falls asleep'],
    [asleep, asleep, 'sleeps on'],
    [asleep, awake('s2'), 'wakes'],
    [awake('s1'), over, 'finishes'],
    [asleep, { ...asleep, state: 'failed' }, 'fails'],
    [over, over, 'has finished'],
  ]) {
    assert.ok(holds(opened(from), to), `the same one ${when}`);
    assert.equal(holds(opened(from), { ...to, generation: '9'.repeat(64) }), null, `another generation ${when}`);
    assert.equal(holds(opened(from), { ...to, privateRoot: 'other' }), null, `another private root ${when}`);
    assert.equal(holds(opened(from), { ...to, id: 't9' }), null, `another thread ${when}`);
    assert.equal(holds(opened(from), to, 'm2'), null, `another mission ${when}`);
  }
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

test('A finished thread is in « Tous les sujets » alone, says how it ended, and never looks live', () => {
  const ctx = { offline: false, target: 'local', connection: '{"pid":4242}' };
  const over = { generation: 'g', privateRoot: 'parent' };
  const members = [
    makeMember({ id: 't1', slug: 'export', state: 'resolved', stage: 'done', base: '#7 · Merged', ...over }),
    makeMember({ id: 't2', slug: 'photo', state: 'failed', base: 'Failed: no disk left', ...over }),
    makeMember({ id: 't3', slug: 'guide', state: 'resolved', stage: 'done', base: 'Finished', session: null, pane: null, ...over }),
  ];
  const board = makeBoard({ missions: [{ id: 'm1', name: 'Portail', members }] });
  assert.deepEqual(observedAgents(board, ctx).items, []);
  assert.deepEqual(observedAgents(board, { ...ctx, sleeping: true }).items, []);
  const { items } = observedAgents(board, { ...ctx, finished: true });
  assert.deepEqual(
    Object.fromEntries(items.map(({ thread, present, livePositive, finished }) => [thread.member, [present, livePositive, finished]])),
    {
      t1: ['PR fusionnée', false, true],
      t2: ['En échec · no disk left', false, true],
      t3: ['Travail terminé', false, true],
    },
  );
  assert.ok(items.every(({ exactRef }) => exactRef));
  assert.equal(observed({ state: 'sleeping' }), undefined);
  assert.equal(observed({ pr: { number: 7, state: 'MERGED', url: '', title: '' } }).finished, false, 'its agent goes on after the merge');
});

test('Two names that read the same are told apart, and a name alone stays short', () => {
  const missions = [
    { id: 'm1', name: 'A', members: [makeMember({ id: 't1', slug: 'prd-12-export', pane: null })] },
    { id: 'm2', name: 'B', members: [makeMember({ id: 't2', slug: 'prd-12-export', project: 'Vitrine', pane: null })] },
    { id: 'm3', name: 'C', members: [makeMember({ id: 't3', slug: 'photo', pane: null })] },
    { id: 'm4', name: 'D', members: [makeMember({ id: 't4', slug: 'prd-7-menu', pane: null })] },
    { id: 'm5', name: 'E', members: [makeMember({ id: 't5', slug: 'prd-8-menu', project: 'Vitrine', pane: null })] },
  ];
  const { items } = observedAgents(makeBoard({ missions }), { offline: false, target: 'local', connection: 'c' });
  const names = Object.fromEntries(items.map((item) => [item.thread.member, toldApart(item, items)]));
  assert.deepEqual(names, {
    t1: 'Export · PRD-12 · Portail',
    t2: 'Export · PRD-12 · Vitrine',
    t3: 'Photo',
    t4: 'Menu · PRD-7',
    t5: 'Menu · PRD-8',
  });
});

test('Two names that read the same in two lists say which list they come from, unless their number tells them apart', () => {
  const agents = [{ name: 'veille', project: 'Portail', state: 'running', fact: '' }];
  const names = (...ids) => {
    const members = ids.map((id) => makeMember({ id, slug: 'veille', pane: null }));
    const { items } = observedAgents(makeBoard({ missions: [{ id: 'm1', name: 'A', members }], agents }), { offline: false, target: 'local', connection: 'c' });
    return items.map((item) => toldApart(item, items)).sort();
  };
  assert.deepEqual(names('t1'), ['Veille · Portail · Catalogue', 'Veille · Portail · Mission']);
  assert.deepEqual(names('t1', 't2'), ['Veille · Portail', 'Veille · Portail · activité 1 sur 2', 'Veille · Portail · activité 2 sur 2']);
});

test('A placed remote member opens its exact page without session or privateRoot and revalidates across states', () => {
  const ctx = { offline: false, target: 'local', connection: '{"pid":4242}' };
  const placed = (overrides = {}) =>
    makeMember({
      id: 't-rem',
      slug: 'export-distant',
      remote: true,
      generation: 'remote:d1',
      privateRoot: null,
      session: null,
      pane: { agent: null, harness: '', state: 'working' },
      ...overrides,
    });
  const reading = (member, mission = 'm1') =>
    makeBoard({ missions: [{ id: mission, name: 'Portail', members: [member] }] });
  const opened = (member) => observedAgents(reading(member), { ...ctx, sleeping: true, finished: true }).items[0];
  const holds = (ref, next, mission = 'm1') => revalidateAgentRef(reading(next, mission), ref, ctx)?.exactRef ?? null;

  const working = opened(placed());
  assert.equal(working.route, 'detail');
  assert.equal(working.exactRef?.remote, true);
  assert.equal(working.exactRef?.session, null);
  assert.equal(working.exactRef?.privateRoot, null);

  const asleep = placed({ state: 'sleeping', pane: null });
  const finished = placed({ state: 'resolved', stage: 'done', pane: null });
  assert.ok(holds(working.exactRef, placed()), 'stays valid while working');
  const asleepRef = holds(working.exactRef, asleep);
  assert.ok(asleepRef, 'stays valid when falling asleep');
  assert.ok(holds(asleepRef, placed()), 'stays valid when waking without a session');
  assert.ok(holds(working.exactRef, finished), 'stays valid when finished');

  assert.equal(holds(working.exactRef, placed({ generation: 'remote:d2' })), null, 'rejects changed dispatch generation');
  assert.equal(holds(working.exactRef, placed({ remote: false, session: 's1' })), null, 'never bridges remote to local');
  assert.equal(opened(placed({ generation: null })).route, 'section');
  assert.equal(opened(placed({ generation: null })).exactRef, null);

  const find = threadLinks(reading(asleep), ctx);
  assert.equal(find('export-distant')?.exactRef?.memberId, 't-rem');
  assert.equal(find('t-rem')?.exactRef?.remote, true);
});
