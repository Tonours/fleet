import { test } from 'node:test';
import assert from 'node:assert/strict';
import fixture from './board.json' with { type: 'json' };
import {
  dateLabel,
  failureOf,
  healthOf,
  lateHour,
  lateLine,
  obstacle,
  present,
  sourceFreshness,
} from '../src/board.ts';

test('a single priority, including hidden needs in the remaining count', () => {
  const snapshot = structuredClone(fixture);
  const { questions, proposals, unknown, trust, blocked } = snapshot.needsYou;
  questions.more = 3;
  proposals.items.push({ agent: 'agent', summary: 'proposal' });
  unknown.items.push({ agent: 'agent', summary: 'uncertain' });
  trust.items.push({ project: 'project' });
  blocked.items.push({ name: 'agent' });
  assert.equal(present(snapshot).attention, 8);
  assert.deepEqual(present(snapshot).priority, { label: 'MCP', text: questions.items[0].text });
  questions.items = [];
  assert.equal(present(snapshot).priority.text, 'uncertain');
  unknown.items = [];
  assert.equal(present(snapshot).priority.text, 'proposal');
  proposals.items = [];
  assert.equal(present(snapshot).priority.text, 'Agent');
  blocked.items = [];
  assert.equal(present(snapshot).priority.text, 'project');
  trust.items = [];
  assert.equal(present(snapshot).priority.label, 'Détail incomplet');
  questions.more = 0;
  assert.equal(present(snapshot).priority, null);
});

test('recent notes sort newest first without mutating the snapshot', () => {
  const snapshot = structuredClone(fixture);
  const newest = snapshot.threads.items[1];
  assert.deepEqual(present(snapshot).threads.map(t => t.id), ['t1', 't2', 't3']);
  assert.deepEqual(snapshot, fixture);
  newest.noteAt = null;
  newest.state = 'new-state';
  const thread = present(snapshot).threads[2];
  assert.equal(thread.date, newest.createdAt);
  assert.equal(thread.state, newest.state);
});

test('the six daemon thread states have French labels and new states stay readable', () => {
  for (const [state, label] of Object.entries({
    starting: 'Démarrage', working: 'En cours', blocked: 'Bloqué',
    sleeping: 'En veille', resolved: 'Terminé', failed: 'En échec', constructor: 'constructor',
  })) {
    const snapshot = structuredClone(fixture);
    snapshot.threads.items[1].state = state;
    assert.equal(present(snapshot).threads[0].state, label);
  }
});

test('only recognized errors are shown and timestamps have sensible fallbacks', () => {
  for (const reason of ['offline', 'incompatible', 'timeout', 'refused', 'invalid', 'unavailable', 'tooLarge']) {
    assert.equal(failureOf(reason), reason);
  }
  for (const reason of ['unexpected', { message: 'detail' }, null, 'constructor']) {
    assert.equal(failureOf(reason), 'offline');
  }
  assert.equal(dateLabel('garbage'), 'Date inconnue');
  const same = dateLabel(fixture.at, fixture.at, new Date(fixture.at));
  assert.match(same, /^\d{2}:\d{2}$/);
  assert.ok(dateLabel(fixture.at, '2026-10-10').length > same.length);
});

test('storage selections rescan after same-window writes and external key swaps', async () => {
  const prior = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  const storage = Object.create({
    get length() { return Object.keys(this).length; },
    setItem(key, value) { this[key] = value; },
    removeItem(key) { delete this[key]; },
  });
  const window = new EventTarget();
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: storage });
  globalThis.window = window;
  try {
    const { keySelection, localStore } = await import('../src/localKeys.ts');
    let scans = 0;
    const find = keySelection((keys, prefix) => {
      scans++;
      return keys.find((key) => key.startsWith(prefix));
    });
    localStore.setItem('pending:a', 'a');
    assert.equal(find('pending:'), 'pending:a');
    assert.equal(find('pending:'), 'pending:a');
    assert.equal(scans, 1);
    localStore.removeItem('pending:a');
    localStore.setItem('pending:b', 'b');
    assert.equal(find('pending:'), 'pending:b');
    storage.removeItem('pending:b');
    storage.setItem('pending:c', 'c');
    window.dispatchEvent(new Event('storage'));
    assert.equal(find('pending:'), 'pending:c');
  } finally {
    delete globalThis.window;
    if (prior) Object.defineProperty(globalThis, 'localStorage', prior);
    else delete globalThis.localStorage;
  }
});

test('S2.1 · four trust items alone, each class alone, and omitted-only needs', () => {
  const empty = () => {
    const snapshot = structuredClone(fixture);
    snapshot.needsYou = {
      questions: { items: [], more: 0 },
      unknown: { items: [], more: 0 },
      proposals: { items: [], more: 0 },
      blocked: { items: [], more: 0 },
      trust: { items: [], more: 0 },
    };
    return snapshot;
  };

  // Four trust items alone.
  const fourTrust = empty();
  fourTrust.needsYou.trust.items = [
    { project: 'api' },
    { project: 'web' },
    { project: 'billing' },
    { project: 'docs' },
  ];
  const trustView = present(fourTrust);
  assert.equal(trustView.attention, 4);
  assert.equal(trustView.questions.length, 0);
  assert.deepEqual(
    trustView.verifications.map((v) => [v.kind, v.title]),
    [
      ['trust', 'api'],
      ['trust', 'web'],
      ['trust', 'billing'],
      ['trust', 'docs'],
    ],
  );
  assert.deepEqual(trustView.priority, { label: 'Accès à vérifier', text: 'api' });
  assert.equal(trustView.omitted.total, 0);

  // Each remaining class alone.
  const unknownOnly = empty();
  unknownOnly.needsYou.unknown.items = [{ agent: 'slack', summary: 'Envoi incertain' }];
  const unknownView = present(unknownOnly);
  assert.equal(unknownView.attention, 1);
  assert.equal(unknownView.verifications[0].kind, 'unknown');
  assert.equal(unknownView.verifications[0].detail, 'Slack');
  assert.deepEqual(unknownView.priority, { label: 'Résultat à vérifier', text: 'Envoi incertain' });

  const proposalOnly = empty();
  proposalOnly.needsYou.proposals.items = [{ agent: 'deploy', summary: 'Publier v2' }];
  const proposalView = present(proposalOnly);
  assert.equal(proposalView.attention, 1);
  assert.equal(proposalView.verifications[0].kind, 'proposal');
  assert.deepEqual(proposalView.priority, { label: 'Deploy', text: 'Publier v2' });

  const blockedOnly = empty();
  blockedOnly.needsYou.blocked.items = [{ name: 'prd-1234-worker-api' }];
  const blockedView = present(blockedOnly);
  assert.equal(blockedView.attention, 1);
  assert.equal(blockedView.verifications[0].kind, 'blocked');
  assert.deepEqual(blockedView.priority, { label: 'Agent bloqué', text: 'Worker api' });
  // A thread of Fleet comes with its id: the owner reads its name.
  const threadOnly = empty();
  threadOnly.desktop = { missions: [{ members: [{ id: 't1a2b3c4d5', slug: 'prd-1234-export-csv' }] }] };
  threadOnly.needsYou.blocked.items = [{ name: 't1a2b3c4d5' }];
  assert.equal(present(threadOnly).verifications[0].title, 'Export csv');

  // Omitted-only needs (more > 0 with zero visible items).
  const omittedOnly = empty();
  omittedOnly.needsYou.trust.more = 3;
  omittedOnly.needsYou.questions.more = 2;
  const omittedView = present(omittedOnly);
  assert.equal(omittedView.attention, 5);
  assert.equal(omittedView.questions.length, 0);
  assert.equal(omittedView.verifications.length, 0);
  assert.equal(omittedView.omitted.total, 5);
  assert.deepEqual(omittedView.omitted.counts, {
    questions: 2,
    unknown: 0,
    proposals: 0,
    blocked: 0,
    trust: 3,
    total: 5,
  });
  assert.deepEqual(omittedView.omitted.breakdown, ['2 décisions', '3 accès à vérifier']);
  assert.deepEqual(omittedView.priority, {
    label: 'Détail incomplet',
    text: 'Consulte Fleet pour voir la suite.',
  });
  assert.equal(omittedView.partial, true);
});

test('S2.1 · excludes kept, desktop.hidden, watches and PRs while tracking partial reads', () => {
  const snapshot = structuredClone(fixture);
  snapshot.needsYou = {
    questions: { items: [], more: 0 },
    unknown: { items: [], more: 0 },
    proposals: { items: [], more: 0 },
    blocked: { items: [], more: 0 },
    trust: { items: [], more: 0 },
    // Runtime extra field that must NEVER be counted as an owner need.
    kept: { items: [{ id: 'k1' }, { id: 'k2' }], more: 23 },
  };
  snapshot.desktop = {
    hidden: 25,
    watch: [{ repo: 'org/app', number: 1, sha: null, seenSha: null, seenAt: null, updatedAt: null, state: 'active' }],
    watchMore: 4,
    moreLive: 10,
    moreWork: 5,
  };
  const clean = present(snapshot);
  assert.equal(clean.attention, 0);
  assert.equal(clean.priority, null);
  assert.equal(clean.verifications.length, 0);
  assert.equal(clean.omitted.total, 0);
  assert.equal(clean.partial, false);

  // Stale source or partial PR read prevents a false all-clear without inflating attention.
  const staleSnap = structuredClone(snapshot);
  staleSnap.sources[0].stale = true;
  assert.equal(present(staleSnap).attention, 0);
  assert.equal(present(staleSnap).partial, true);

  const partialPr = structuredClone(snapshot);
  partialPr.prs.read = 2;
  partialPr.prs.total = 3;
  assert.equal(present(partialPr).attention, 0);
  assert.equal(present(partialPr).partial, true);
});

test('S2.1 · deduplicates only reliable IDs, keeps homonyms, preserves grouping and committed filter', () => {
  const snapshot = structuredClone(fixture);
  snapshot.needsYou = {
    questions: {
      items: [
        { id: 'q-low', priority: 2, createdAt: '2026-12-12T08:00:00Z', asker: 'API', text: 'Question B' },
        { id: 'q-group', priority: 0, members: ['m1', 'm2'], createdAt: '2026-12-12T08:05:00Z', asker: 'MCP', text: 'Groupe A' },
        { id: 'q-group', priority: 0, members: ['m1', 'm2'], createdAt: '2026-12-12T08:05:00Z', asker: 'MCP', text: 'Groupe A' },
        { asker: 'Web', text: 'Homonyme sans ID' },
        { asker: 'Web', text: 'Homonyme sans ID' },
      ],
      more: 1,
    },
    unknown: {
      items: [
        { agent: 'slack', summary: 'Envoi incertain' },
        { agent: 'slack', summary: 'Envoi incertain' },
      ],
      more: 0,
    },
    proposals: {
      items: [
        { agent: 'bot', summary: 'Relancer CI' },
        { agent: 'bot', summary: 'Relancer CI' },
      ],
      more: 0,
    },
    blocked: {
      items: [{ name: 'worker' }, { name: 'worker' }],
      more: 0,
    },
    trust: {
      items: [{ project: 'api' }, { project: 'api' }],
      more: 2,
    },
  };

  const before = structuredClone(snapshot);
  const view = present(snapshot);
  assert.deepEqual(snapshot, before);
  // 4 questions (q-group deduped, both anonymous homonyms kept), sorted with q-group first.
  assert.equal(view.questions.length, 4);
  assert.equal(view.questions[0].id, 'q-group');
  assert.deepEqual(view.questions[0].members, ['m1', 'm2']);
  assert.equal(new Set(view.questionEntries.map((e) => e.key)).size, 4);
  // All 8 non-question homonyms kept with distinct local keys.
  assert.equal(view.verifications.length, 8);
  assert.equal(new Set(view.verifications.map((v) => v.key)).size, 8);
  // 4 questions + 8 verifications + (1 + 2) omitted = 15.
  assert.equal(view.attention, 15);

  // Committed filters only matching reliable IDs.
  const afterCommit = present(snapshot, { committed: ['q-group'] });
  assert.equal(afterCommit.questions.length, 3);
  assert.ok(!afterCommit.questions.some((q) => q.id === 'q-group'));
  assert.equal(afterCommit.attention, 14);
});

test('G2 · sourceFreshness distinguishes confirmed idle, stale, partial, paused and disconnected', (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse(fixture.at) });
  const empty = () => {
    const snapshot = structuredClone(fixture);
    snapshot.needsYou = {
      questions: { items: [], more: 0 },
      unknown: { items: [], more: 0 },
      proposals: { items: [], more: 0 },
      blocked: { items: [], more: 0 },
      trust: { items: [], more: 0 },
    };
    snapshot.sources = [{ name: 'github', stale: false, readAt: snapshot.at }];
    snapshot.prs = { total: 3, read: 3, requests: [] };
    snapshot.threads = { items: [], more: 0 };
    snapshot.paused = false;
    return snapshot;
  };

  // Confirmed idle.
  const idle = sourceFreshness(empty());
  assert.equal(idle.kind, 'idle');
  assert.equal(idle.confirmedIdle, true);
  assert.equal(idle.tone, undefined);
  assert.equal(idle.label, 'tout est à jour');
  assert.equal(idle.detail, 'à jour');

  // Active attention with fresh sources is NOT idle.
  const active = sourceFreshness({ ...fixture, sources: empty().sources });
  assert.equal(active.kind, 'fresh');
  assert.equal(active.confirmedIdle, false);
  assert.equal(active.tone, undefined);
  assert.equal(active.label, 'tout est à jour');

  // Nor is a pull request that waits for the owner.
  const merges = empty();
  merges.prs.groups = [{ key: 'merge', items: [{ forYou: true }] }];
  assert.equal(sourceFreshness(merges).confirmedIdle, false);
  merges.prs.groups[0].items[0].forYou = false;
  assert.equal(sourceFreshness(merges).confirmedIdle, true);

  // Stale source wins over idle, even when connected.
  const staleSnap = empty();
  staleSnap.sources = [{ name: 'github', stale: true }];
  const stale = sourceFreshness(staleSnap);
  assert.equal(stale.kind, 'stale');
  assert.equal(stale.confirmedIdle, false);
  assert.equal(stale.tone, 'warning');
  assert.equal(stale.label, 'GitHub n’a pas encore répondu');
  assert.equal(stale.detail, 'GitHub : aucune lecture');
  staleSnap.sources = [{ name: 'github', stale: true, readAt: at(8, 10) }];
  assert.equal(sourceFreshness(staleSnap).label, 'GitHub ne répond plus depuis 08:10');
  assert.equal(sourceFreshness(staleSnap).detail, 'GitHub : 08:10');
  staleSnap.sources.push({ name: 'watcher', stale: true, readAt: at(8, 40) });
  assert.equal(sourceFreshness(staleSnap).label, 'GitHub ne répond plus depuis 08:10, Le suivi des reviews ne répond plus depuis 08:40');
  assert.equal(sourceFreshness(staleSnap).detail, '2 sources en retard');

  // Partial PR read.
  const partialSnap = empty();
  partialSnap.prs.read = 1;
  const partial = sourceFreshness(partialSnap);
  assert.equal(partial.kind, 'partial');
  assert.equal(partial.confirmedIdle, false);
  assert.equal(partial.tone, 'warning');
  assert.equal(partial.label, 'relevé partiel');
  assert.equal(partial.detail, 'relevé partiel');

  // Paused is never confirmed idle.
  const pausedSnap = empty();
  pausedSnap.paused = true;
  const paused = sourceFreshness(pausedSnap);
  assert.equal(paused.kind, 'paused');
  assert.equal(paused.confirmedIdle, false);
  assert.equal(paused.tone, undefined);
  assert.equal(paused.label, 'en pause');
  // It comes first, since it stops every send. What the reading itself lacks is still said, with a dot.
  const both = sourceFreshness({ ...staleSnap, paused: true });
  assert.equal(both.kind, 'paused');
  assert.equal(both.tone, 'warning');
  assert.equal(both.label, 'en pause, GitHub ne répond plus depuis 08:10, Le suivi des reviews ne répond plus depuis 08:40');
  assert.equal(both.detail, 'en pause, 2 sources en retard');
  const cut = sourceFreshness({ ...partialSnap, paused: true });
  assert.deepEqual([cut.kind, cut.tone, cut.label, cut.detail], ['paused', 'warning', 'en pause, relevé partiel', 'en pause, relevé partiel']);

  // Disconnected is never confirmed idle.
  const offline = sourceFreshness(empty(), { error: 'offline' });
  assert.equal(offline.kind, 'disconnected');
  assert.equal(offline.confirmedIdle, false);
  assert.equal(offline.tone, 'warning');
  // It counts from the last reading that worked, and comes before everything else.
  const lost = (error, snapshot = empty()) => sourceFreshness({ ...snapshot, paused: true }, { error, at: new Date().toISOString() });
  assert.match(lost('offline').label, /^hors connexion depuis \d\d:\d\d$/);
  assert.match(lost('timeout').label, /^Fleet ne répond pas depuis \d\d:\d\d$/);
  assert.match(lost('offline').detail, /^relevé de \d\d:\d\d$/);
  assert.match(lost('offline', partialSnap).label, /^hors connexion depuis \d\d:\d\d, relevé partiel$/);
  assert.match(lost('offline', partialSnap).detail, /^relevé de \d\d:\d\d, relevé partiel$/);
  assert.match(lost('offline', staleSnap).detail, /^relevé de \d\d:\d\d, 2 sources en retard$/);
});

/** An hour of the day of the fixture, in local time like the labels. */
const at = (hours, minutes) => new Date(new Date(fixture.at).setHours(hours, minutes, 0, 0)).toISOString();

test('A late source is said once, with its hour and what it makes doubtful', (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse(fixture.at) });
  const snapshot = structuredClone(fixture);
  snapshot.sources = [
    { name: 'github', stale: false, readAt: at(8, 10) },
    { name: 'linear', stale: false, readAt: at(8, 20) },
    { name: 'watcher', stale: false, readAt: at(8, 30) },
  ];
  assert.equal(lateLine(snapshot), '');
  assert.equal(lateHour(snapshot), '');
  snapshot.sources[0].stale = true;
  assert.equal(lateLine(snapshot), 'GitHub ne répond plus depuis 08:10. L’état des PR peut dater.');
  assert.equal(lateHour(snapshot), ' à 08:10');
  snapshot.sources[2].stale = true;
  assert.equal(
    lateLine(snapshot),
    'GitHub ne répond plus depuis 08:10. L’état des PR peut dater. Le suivi des reviews ne répond plus depuis 08:30. Les reviews peuvent dater.',
  );
  // Another source says nothing about the state of a PR, and one that Desktop does not know keeps its name.
  snapshot.sources = [{ name: 'linear', stale: true, readAt: at(8, 20) }, { name: 'meteo', stale: true, readAt: at(8, 25) }];
  assert.equal(lateHour(snapshot), '');
  assert.equal(lateLine(snapshot), 'Linear ne répond plus depuis 08:20. Les tickets peuvent dater. meteo ne répond plus depuis 08:25.');
  // Without a first reading there is no hour to give.
  snapshot.sources = [{ name: 'github', stale: true, readAt: null }];
  assert.equal(lateLine(snapshot), 'GitHub n’a pas encore répondu.');
  assert.equal(lateHour(snapshot), '');
});

test('A sentence that ends with a day has one point', (t) => {
  const [then, now] = ['2026-12-03T12:00:00Z', '2026-12-15T12:00:00Z'];
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse(now) });
  const snapshot = { ...structuredClone(fixture), at: now, sources: [{ name: 'github', stale: true, readAt: then }] };
  assert.equal(lateLine(snapshot), 'GitHub ne répond plus depuis le 3 déc. L’état des PR peut dater.');
  assert.equal(obstacle(snapshot, 'local', 'offline', then), 'Hors connexion depuis le 3 déc.');
});

test('What stops the owner from sending has one cause, the strongest first', () => {
  const free = structuredClone(fixture);
  free.paused = false;
  free.desktop = { dialogue: true, decisions: true };
  const now = new Date().toISOString();
  assert.equal(obstacle(free, 'local', null, now), '');
  const paused = { ...free, paused: true };
  assert.equal(obstacle(paused, 'local', null, now), 'Fleet est en pause, rien ne part.');
  for (const [error, cause] of [
    ['offline', 'Hors connexion'],
    ['timeout', 'Fleet ne répond pas'],
    ['unavailable', 'Relevé indisponible'],
    ['tooLarge', 'Relevé trop volumineux'],
    ['invalid', 'Réponse de Fleet illisible'],
    ['refused', 'Accès refusé par Fleet'],
    ['incompatible', 'Version de Fleet incompatible'],
  ])
    assert.match(obstacle(paused, 'local', error, now), new RegExp(`^${cause} depuis \\d\\d:\\d\\d\\.$`));
  assert.equal(
    obstacle({ ...free, desktop: null }, 'local', null, now),
    'Aperçu limité. Mets Fleet à jour pour répondre et lui écrire d’ici.',
  );
  assert.equal(obstacle({ ...free, desktop: {} }, 'local', null, now), 'Lecture seule sur ce poste.');
  assert.equal(obstacle({ ...free, desktop: {} }, 'macbook-work', null, now), 'Lecture seule sur macbook-work.');
  assert.equal(
    obstacle({ ...free, desktop: { decisions: true } }, 'local', null, now),
    'La conversation n’est pas activée sur ce poste.',
  );
});

test('a machine is told in two words, and only one that has answered does not answer any more', () => {
  const answers = { ...fixture, paused: false, desktop: { dialogue: true } };
  for (const [board, error, word] of [
    [answers, null, 'répond'],
    [{ ...answers, paused: true }, null, 'en pause'],
    [{ ...answers, desktop: {} }, null, 'lecture seule'],
    [{ ...answers, desktop: null }, null, 'lecture seule'],
    [answers, 'offline', 'ne répond plus'],
    [answers, 'timeout', 'ne répond plus'],
    [answers, 'tooLarge', 'à vérifier'],
    [null, 'offline', 'ne répond pas'],
    [{ desktop: { dialogue: false, decisions: true } }, null, 'répond'],
    [null, 'refused', 'à vérifier'],
    [null, null, 'connexion…'],
  ])
    assert.equal(healthOf(board, error), word, `${JSON.stringify(board && [board.paused, board.desktop])} ${error}`);
});

test('G2 · missing observations and truncated agent or review lists cannot confirm idle', () => {
  const clean = structuredClone(fixture);
  clean.needsYou.questions.items = [];
  clean.threads.items = [];
  clean.sources[0].readAt = clean.at;
  clean.prs.requests = [];
  for (const patch of [
    { sources: [] },
    { sources: [{ name: 'github', stale: false, readAt: null }] },
    { desktop: { watchError: true } },
    { desktop: { watchMore: 1 } },
    { desktop: { requestsMore: 1 } },
    { desktop: { moreLive: 1 } },
    { desktop: { moreWork: 1 } },
  ]) {
    const status = sourceFreshness({ ...clean, ...patch });
    assert.equal(status.kind, 'partial', JSON.stringify(patch));
    assert.ok(status.partialReasons.length);
    assert.equal(status.confirmedIdle, false);
  }
  for (const patch of [
    { desktop: { agents: [{ state: 'running' }] } },
    { threads: fixture.threads },
  ]) {
    const status = sourceFreshness({ ...clean, ...patch });
    assert.equal(status.kind, 'fresh');
    assert.equal(status.confirmedIdle, false);
  }
});
