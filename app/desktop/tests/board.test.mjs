import { test } from 'node:test';
import assert from 'node:assert/strict';
import fixture from './board.json' with { type: 'json' };
import { dateLabel, failureOf, present } from '../src/board.ts';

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
  assert.equal(present(snapshot).priority.text, 'agent');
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
  const same = dateLabel(fixture.at, fixture.at);
  assert.match(same, /^\d{2}:\d{2}$/);
  assert.ok(dateLabel(fixture.at).length > same.length);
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
  assert.equal(unknownView.verifications[0].detail, 'slack');
  assert.deepEqual(unknownView.priority, { label: 'Résultat à vérifier', text: 'Envoi incertain' });

  const proposalOnly = empty();
  proposalOnly.needsYou.proposals.items = [{ agent: 'deploy', summary: 'Publier v2' }];
  const proposalView = present(proposalOnly);
  assert.equal(proposalView.attention, 1);
  assert.equal(proposalView.verifications[0].kind, 'proposal');
  assert.deepEqual(proposalView.priority, { label: 'deploy', text: 'Publier v2' });

  const blockedOnly = empty();
  blockedOnly.needsYou.blocked.items = [{ name: 'worker-api' }];
  const blockedView = present(blockedOnly);
  assert.equal(blockedView.attention, 1);
  assert.equal(blockedView.verifications[0].kind, 'blocked');
  assert.deepEqual(blockedView.priority, { label: 'Agent bloqué', text: 'worker-api' });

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
