import assert from 'node:assert/strict';
import { test } from 'node:test';
import { canMergePull, checkLabel, checkLook, githubStaleAt, groupOfPull, isFullHead, pullFoot, pullSteps, reconcileSheets, reviewFoot, reviewSteps } from '../src/lonePull.ts';

function boardWith({ group = 'merge', fact = 'Ready to merge', githubStale = false, githubAt = '2026-07-16T06:10:00Z' } = {}) {
  return {
    at: '2026-07-16T06:12:00Z',
    paused: false,
    sources: [{ name: 'github', stale: githubStale, readAt: githubAt }],
    needsYou: {
      questions: { items: [], more: 0 },
      proposals: { items: [], more: 0 },
      unknown: { items: [], more: 0 },
      blocked: { items: [], more: 0 },
      trust: { items: [], more: 0 },
    },
    threads: { items: [], more: 0 },
    prs: {
      total: 1,
      read: 1,
      readAt: githubAt,
      groups: [
        {
          key: group,
          items: [
            {
              repo: 'atelier/portail',
              number: 42,
              title: 'Affiner les droits',
              fact,
              head: 'a'.repeat(40),
              updatedAt: '2026-07-16T06:00:00Z',
              forYou: group !== 'waiting' && group !== 'progress',
            },
          ],
        },
      ],
      requests: [],
    },
  };
}

const pr = {
  repo: 'atelier/portail',
  number: 42,
  title: 'Affiner les droits',
  fact: 'Ready to merge',
  head: 'a'.repeat(40),
  updatedAt: '2026-07-16T06:00:00Z',
  forYou: true,
};

test('merge guard allows merge only for merge group when present, online and without unsent corrections', () => {
  assert.equal(canMergePull({ group: 'merge', omitted: false, offline: false, held: 0 }), true);
  for (const group of ['feedback', 'blocked', 'announce', 'waiting', 'progress', undefined]) {
    assert.equal(canMergePull({ group, omitted: false, offline: false, held: 0 }), false, String(group));
  }
  assert.equal(canMergePull({ group: 'merge', omitted: true, offline: false, held: 0 }), false);
  assert.equal(canMergePull({ group: 'merge', omitted: false, offline: true, held: 0 }), false);
  assert.equal(canMergePull({ group: 'merge', omitted: false, offline: false, held: 1 }), false);
  assert.equal(canMergePull({ group: 'merge', omitted: false, offline: false, held: 0, validHead: false }), false);
  assert.equal(canMergePull({ group: 'merge', omitted: false, offline: false, held: 0, detailRead: false }), false);
  assert.equal(canMergePull({ group: 'merge', omitted: false, offline: false, held: 0, headChanged: true }), false);
  assert.equal(canMergePull({ group: 'merge', omitted: false, offline: false, held: 0, problem: true }), false);
  assert.equal(isFullHead(null), false);
  assert.equal(isFullHead('abc1234'), false);
  assert.equal(isFullHead('a'.repeat(40)), true);
});

test('pullFoot refuses merge and needsRead when detail was not read or head is missing/short', () => {
  const staleBoard = boardWith({ group: 'merge', githubStale: true });
  const unreadFoot = pullFoot({
    pr,
    group: 'merge',
    board: staleBoard,
    detailRead: false,
    headChanged: true,
    held: 0,
    omitted: false,
    offline: false,
    hasReviewRequest: false,
  });
  assert.equal(unreadFoot.canMerge, false);
  assert.equal(unreadFoot.needsRead, false);

  for (const badHead of [null, 'abc1234']) {
    const badFoot = pullFoot({
      pr: { ...pr, head: badHead },
      group: 'merge',
      board: boardWith({ group: 'merge', githubStale: false }),
      detailRead: true,
      held: 0,
      omitted: false,
      offline: false,
      hasReviewRequest: false,
    });
    assert.equal(badFoot.canMerge, false, String(badHead));
  }
});

test('pullFoot gates merge behind reading a new commit when head changes while open', () => {
  const board = boardWith({ group: 'merge', githubStale: false });
  const foot = pullFoot({
    pr,
    group: 'merge',
    board,
    unread: 0,
    held: 0,
    omitted: false,
    offline: false,
    hasReviewRequest: false,
    headChanged: true,
  });
  assert.equal(foot.canMerge, false);
  assert.equal(foot.needsRead, true);
  assert.equal(foot.word, 'Un nouveau commit est là');
});

test('pullSteps includes Résultat before Changement only when proofs are shown', () => {
  const withResult = pullSteps({
    group: 'merge',
    unread: 1,
    canMerge: true,
    stale: false,
    result: { shown: true, step: ['success', 'vérifié'] },
  });
  assert.deepEqual(
    withResult.slice(0, 2).map(({ id, name, look, says }) => ({ id, name, look, says })),
    [
      { id: 'result', name: 'Résultat', look: 'success', says: 'vérifié' },
      { id: 'building', name: 'Changement', look: 'read', says: 'fait' },
    ],
  );
  const withFeedbackAndResult = pullSteps({
    group: 'feedback',
    unread: 0,
    canMerge: false,
    stale: true,
    result: { shown: true, step: ['destructive', 'en échec'] },
  });
  assert.deepEqual(
    withFeedbackAndResult.slice(0, 3).map(({ id, look }) => ({ id, look })),
    [
      { id: 'reviewing', look: 'muted' },
      { id: 'result', look: 'muted' },
      { id: 'building', look: 'muted' },
    ],
  );
  const withoutResult = pullSteps({ group: 'merge', unread: 0, canMerge: true, stale: false, result: { shown: false } });
  assert.equal(withoutResult.some((s) => s.id === 'result'), false);

  const snapshotSteps = pullSteps({ group: 'merge', canMerge: true, stale: false, snapshotOnly: true, showReview: false });
  assert.deepEqual(snapshotSteps.map(({ id }) => id), ['building', 'ready']);
  const snapshotFeedback = pullSteps({ group: 'feedback', canMerge: false, stale: false, snapshotOnly: true, showReview: true });
  assert.deepEqual(snapshotFeedback.map(({ id }) => id), ['reviewing', 'building', 'ready']);
});

test('githubStaleAt returns the GitHub read timestamp only when GitHub is stale and observed', () => {
  assert.equal(githubStaleAt(boardWith({ githubStale: false })), undefined);
  assert.equal(githubStaleAt(boardWith({ githubStale: true, githubAt: '2026-07-16T06:10:00Z' })), '2026-07-16T06:10:00Z');
  assert.equal(githubStaleAt(boardWith({ githubStale: true, githubAt: null })), undefined);
});

test('groupOfPull matches case-insensitively on repository', () => {
  const board = boardWith({ group: 'announce' });
  assert.equal(groupOfPull({ repo: 'Atelier/Portail', number: 42 }, board), 'announce');
  assert.equal(groupOfPull({ repo: 'atelier/other', number: 42 }, board), undefined);
});

test('pullFoot separates what is proved from what is not, and dates stale GitHub readings', () => {
  const board = boardWith({ group: 'merge', githubStale: true });
  const detail = {
    body: 'Texte',
    author: 'Alice',
    branch: 'feat/roles',
    baseBranch: 'main',
    changed: 2,
    comments: { partial: false, items: [] },
    threads: [],
    partial: false,
    checks: {
      partial: false,
      summary: 'SUCCESS',
      items: [
        { name: 'build', status: 'SUCCESS', url: null },
        { name: 'tests', status: 'SUCCESS', url: null },
      ],
    },
  };
  const foot = pullFoot({
    pr,
    group: 'merge',
    board,
    detail,
    unread: 2,
    held: 0,
    omitted: false,
    offline: false,
    hasReviewRequest: false,
  });
  assert.equal(foot.canMerge, true);
  assert.equal(foot.datedAt, '2026-07-16T06:10:00Z');
  assert.deepEqual(foot.proved, ['Contrôles, 2 réussis']);
  assert.deepEqual(
    foot.left.map(({ says, to }) => [says, to]),
    [['2 fichiers à lire', 'building']],
  );
});

test('pullFoot warns on partial checks, failing checks, open threads and announce group without loosening merge', () => {
  const board = boardWith({ group: 'announce', fact: 'Green · not announced' });
  const detail = {
    body: '',
    author: 'Alice',
    branch: 'feat/table',
    baseBranch: 'main',
    changed: 2,
    comments: { partial: false, items: [] },
    threads: [{ path: 'src/roles.ts', line: 27, resolved: false, outdated: false, discussion: { partial: false, items: [] } }],
    partial: false,
    checks: {
      partial: true,
      summary: null,
      items: [
        { name: 'build', status: 'SUCCESS', url: null },
        { name: 'lint', status: 'FAILURE', url: null },
      ],
    },
  };
  const foot = pullFoot({
    pr: { ...pr, fact: 'Green · not announced' },
    group: 'announce',
    board,
    detail,
    unread: 0,
    held: 0,
    omitted: false,
    offline: false,
    hasReviewRequest: true,
  });
  assert.equal(foot.canMerge, false);
  assert.equal(foot.canAskReview, true);
  assert.equal(foot.word, 'À faire relire');
  assert.ok(foot.left.some(({ says, tone }) => says.includes('en échec') && tone === 'warning'));
  assert.ok(foot.left.some(({ says, tone }) => says.includes('partiels') && tone === 'warning'));
  assert.ok(foot.left.some(({ says, tone }) => says.includes('fil de review ouvert') && tone === 'attention'));
  assert.ok(foot.proved.includes('Plus aucun fichier à lire'));
});

test('pullFoot places base conflicts before unread files in folded foot order', () => {
  const board = boardWith({ group: 'blocked', fact: 'Conflicts with base' });
  const foot = pullFoot({
    pr: board.prs.groups[0].items[0],
    group: 'blocked',
    board,
    unread: 2,
    held: 0,
    omitted: false,
    offline: false,
    hasReviewRequest: false,
  });
  const briefs = foot.left.map(({ brief }) => brief);
  assert.equal(briefs.indexOf('conflits avec la base') >= 0, true);
  assert.equal(briefs.indexOf('2 fichiers à lire') >= 0, true);
  assert.ok(
    briefs.indexOf('conflits avec la base') < briefs.indexOf('2 fichiers à lire'),
    `expected conflicts before unread files, got ${JSON.stringify(briefs)}`,
  );
});

test('pullSteps puts Le retour first on feedback and tracks unread files and check tone', () => {
  const steps = pullSteps({
    group: 'feedback',
    detail: {
      body: 'Body',
      author: 'Alice',
      branch: 'fix',
      baseBranch: 'main',
      changed: 1,
      comments: { partial: false, items: [] },
      threads: [{ path: 'src/roles.ts', line: 27, resolved: false, outdated: false, discussion: { partial: false, items: [] } }],
      partial: false,
      checks: { partial: false, summary: 'SUCCESS', items: [{ name: 'build', status: 'SUCCESS', url: null }] },
    },
    unread: 1,
    canMerge: false,
    stale: false,
  });
  assert.equal(steps[0].id, 'reviewing');
  assert.equal(steps[0].name, 'Le retour');
  assert.equal(steps[0].look, 'attention');
  assert.equal(steps.find((s) => s.id === 'building')?.count, '1 à lire');
  assert.equal(steps.find((s) => s.id === 'checking')?.look, 'success');
  assert.equal(checkLook('FAILURE'), 'destructive');
  assert.equal(checkLook('IN_PROGRESS'), 'running');
  const checksOf = (...statuses) =>
    pullSteps({
      group: 'feedback',
      detail: { threads: [], comments: { partial: false, items: [] }, checks: { partial: false, items: statuses.map((status) => ({ name: status, status, url: null })) } },
      unread: 0,
      canMerge: false,
      stale: false,
    }).find((s) => s.id === 'checking');
  assert.equal(checksOf('CANCELLED').says, 'à vérifier');
  assert.equal(checksOf('SUCCESS', 'CANCELLED').look, 'next');
  assert.equal(checksOf('SUCCESS', 'NEUTRAL', 'SKIPPED').says, 'fait');
  assert.equal(checkLabel('TIMED_OUT'), 'Délai dépassé');
});

test('reviewFoot never offers merge, states what is owed or to check, and dates stale GitHub readings', () => {
  const freshBoard = boardWith({ group: 'merge', githubStale: false });
  const detail = {
    body: 'Corriger les exemples.',
    author: 'lea',
    branch: 'docs/examples',
    baseBranch: 'main',
    changed: 2,
    comments: { partial: false, items: [] },
    threads: [{ path: 'exemples/connexion.md', line: 5, resolved: false, outdated: false, discussion: { partial: false, items: [] } }],
    partial: false,
    checks: {
      partial: false,
      summary: 'SUCCESS',
      items: [
        { name: 'build', status: 'SUCCESS', url: null },
        { name: 'tests', status: 'SUCCESS', url: null },
      ],
    },
  };
  const owed = reviewFoot({
    requested: { title: 'Corriger les exemples', author: 'lea' },
    causes: [],
    failed: false,
    done: false,
    board: freshBoard,
    detail,
    unread: 2,
    offline: false,
  });
  assert.equal(owed.canMerge, false);
  assert.equal(owed.word, 'À relire');
  assert.equal(owed.mark, 'attention');
  assert.equal(owed.datedAt, undefined);
  assert.deepEqual(owed.proved, ['Contrôles, 2 réussis']);
  assert.ok(owed.left.some(({ says, to }) => says === '2 fichiers à lire' && to === 'building'));
  assert.ok(owed.left.some(({ says, to }) => says === '1 fil de review ouvert' && to === 'reviewing'));

  const incident = reviewFoot({
    requested: undefined,
    causes: ['Échec de la relecture', 'Réactions indisponibles'],
    failed: true,
    done: false,
    board: boardWith({ githubStale: true }),
    unread: 0,
    offline: false,
  });
  assert.equal(incident.canMerge, false);
  assert.equal(incident.word, 'À vérifier');
  assert.equal(incident.mark, 'destructive');
  assert.equal(incident.datedAt, '2026-07-16T06:10:00Z');
  assert.ok(incident.left.some(({ says, to, tone }) => says === 'Échec de la relecture' && to === 'ask' && tone === 'warning'));
  assert.ok(incident.left.some(({ says, to, tone }) => says === 'Réactions indisponibles' && to === 'ask' && tone === 'warning'));

  const done = reviewFoot({
    requested: undefined,
    causes: [],
    failed: false,
    done: true,
    board: freshBoard,
    offline: false,
  });
  assert.equal(done.canMerge, false);
  assert.equal(done.word, 'Relue');
  assert.equal(done.mark, 'success');

  // Point 2: unavailable requests never claim Relue and always date the state.
  const unavailable = reviewFoot({
    requested: { title: 'Corriger les exemples', author: 'lea' },
    causes: [],
    failed: false,
    done: true,
    board: freshBoard,
    offline: false,
    requestsUnavailable: true,
    requestsAt: '2026-07-16T06:05:00Z',
  });
  assert.equal(unavailable.canMerge, false);
  assert.notEqual(unavailable.word, 'Relue');
  assert.equal(unavailable.datedAt, '2026-07-16T06:05:00Z');
  assert.ok(unavailable.left.some(({ says, tone }) => says === 'Demandes GitHub indisponibles' && tone === 'warning'));
  const staleToo = reviewFoot({
    requested: { title: 'Corriger les exemples', author: 'lea' },
    causes: [],
    failed: false,
    done: false,
    board: { ...freshBoard, sources: [{ name: 'github', stale: true, readAt: '2026-07-16T07:00:00Z' }] },
    offline: false,
    requestsUnavailable: true,
    requestsAt: '2026-07-16T06:05:00Z',
  });
  assert.equal(staleToo.datedAt, '2026-07-16T06:05:00Z');

  const unavailableUnrequested = reviewFoot({
    requested: undefined,
    causes: [],
    failed: false,
    done: true,
    board: freshBoard,
    offline: false,
    requestsUnavailable: true,
    requestsAt: '2026-07-16T06:05:00Z',
  });
  assert.equal(unavailableUnrequested.word, 'Demandes indisponibles');
  assert.equal(unavailableUnrequested.mark, 'warning');
  assert.equal(unavailableUnrequested.datedAt, '2026-07-16T06:05:00Z');

  // Point 7: same word ("À relire") as the tab when a review is due alongside an alert.
  const dueWithAlert = reviewFoot({
    requested: { title: 'Corriger les exemples', author: 'lea' },
    causes: ['Réactions indisponibles'],
    failed: false,
    done: true,
    board: freshBoard,
    offline: false,
  });
  assert.equal(dueWithAlert.word, 'À relire');
  assert.equal(dueWithAlert.mark, 'warning');
  assert.ok(dueWithAlert.left.some(({ says }) => says === 'Réactions indisponibles'));

  // Detail read failure or refusal after a good reading dates the kept detail.
  const keptAfterRefusal = reviewFoot({
    requested: { title: 'Corriger les exemples', author: 'lea' },
    causes: [],
    failed: false,
    done: false,
    board: freshBoard,
    detail,
    unread: 0,
    offline: false,
    detailFailed: true,
    detailAt: '2026-07-16T06:08:00Z',
  });
  assert.equal(keptAfterRefusal.canMerge, false);
  assert.equal(keptAfterRefusal.datedAt, '2026-07-16T06:08:00Z');

  // Refused review never claims À relire or green Relue even when done was true from an earlier run.
  const refusedFoot = reviewFoot({
    requested: { title: 'Corriger les exemples', author: 'lea' },
    causes: [],
    failed: false,
    done: true,
    board: freshBoard,
    offline: false,
    refused: true,
  });
  assert.equal(refusedFoot.word, 'Plus demandée');
  assert.equal(refusedFoot.mark, 'resting');
});

test('reviewSteps starts with La demande, tracks unread files and checks, and never includes Fusion', () => {
  const steps = reviewSteps({
    requested: true,
    causes: [],
    failed: false,
    done: false,
    detail: {
      body: 'Corriger les exemples.',
      author: 'lea',
      branch: 'docs/examples',
      baseBranch: 'main',
      changed: 2,
      comments: { partial: false, items: [{ text: 'Bon point', author: 'tom', at: '2026-07-16T06:00:00Z', url: null }] },
      threads: [],
      partial: false,
      checks: { partial: false, summary: 'SUCCESS', items: [{ name: 'build', status: 'SUCCESS', url: null }] },
    },
    trackingCount: 1,
    unread: 2,
    stale: false,
  });
  assert.deepEqual(
    steps.map(({ id, name }) => [id, name]),
    [
      ['ask', 'La demande'],
      ['building', 'Changement'],
      ['checking', 'Contrôles'],
      ['reviewing', 'Relecture'],
      ['description', 'Description'],
      ['ready', 'Ta relecture'],
    ],
  );
  assert.equal(steps.some((s) => s.name === 'Fusion'), false);
  assert.equal(steps[0].look, 'attention');
  assert.equal(steps[1].count, '2 à lire');
  assert.equal(steps[1].look, 'read');
  assert.equal(steps[2].look, 'success');

  const withoutDetail = reviewSteps({
    requested: false,
    causes: ['Ordre inconnu'],
    failed: false,
    done: false,
    trackingCount: 2,
    stale: true,
  });
  assert.equal(withoutDetail.some((s) => s.id === 'description'), false);
  assert.equal(withoutDetail[0].look, 'muted');
  assert.equal(withoutDetail[0].says, 'lecture datée');

  // Point 7: Relecture step never shows green "fait" while review is due or a thread is open.
  const dueDone = reviewSteps({
    requested: true,
    causes: [],
    failed: false,
    done: true,
    detail: {
      body: 'Corriger.',
      author: 'lea',
      branch: 'docs/examples',
      baseBranch: 'main',
      changed: 1,
      comments: { partial: false, items: [] },
      threads: [{ path: 'a.md', line: 1, resolved: false, outdated: false, discussion: { partial: false, items: [] } }],
      partial: false,
      checks: { partial: false, summary: 'SUCCESS', items: [{ name: 'build', status: 'SUCCESS', url: null }] },
    },
    trackingCount: 1,
    unread: 0,
    stale: false,
  });
  const reviewStep = dueDone.find((s) => s.id === 'reviewing');
  assert.equal(reviewStep?.look, 'attention');
  assert.equal(reviewStep?.says, 'à toi');
});

test('reconcileSheets keeps mounted sheets per open tab and updates fresh items in place', () => {
  const held = [{ id: 'tab-1', pr: 'personal:a/b#1' }, { id: 'tab-2', pr: 'personal:a/b#2' }];
  const item1 = { repo: 'a/b', number: 1, v: 1 };
  const item1v2 = { repo: 'a/b', number: 1, v: 2 };
  const item2 = { repo: 'a/b', number: 2, v: 1 };
  const r1 = reconcileSheets([], {
    held,
    tab: 'tab-1',
    visible: true,
    selected: item1,
    keyOf: (x) => `${x.repo}#${x.number}`,
    pullOf: (x) => `personal:${x.repo}#${x.number}`,
    fresh: () => undefined,
  });
  assert.equal(r1.kept.length, 1);
  assert.equal(r1.page?.key, 1);

  const r2 = reconcileSheets(r1.kept, {
    held,
    tab: 'tab-2',
    visible: true,
    selected: item2,
    keyOf: (x) => `${x.repo}#${x.number}`,
    pullOf: (x) => `personal:${x.repo}#${x.number}`,
    fresh: (x) => (x.number === 1 ? item1v2 : undefined),
  });
  assert.equal(r2.kept.length, 2);
  assert.equal(r2.kept[0].item.v, 2);
  assert.equal(r2.page?.item, item2);

  // Closing tab-1 drops its mounted sheet.
  const r3 = reconcileSheets(r2.kept, {
    held: [held[1]],
    tab: 'tab-2',
    visible: true,
    selected: item2,
    keyOf: (x) => `${x.repo}#${x.number}`,
    pullOf: (x) => `personal:${x.repo}#${x.number}`,
    fresh: () => undefined,
  });
  assert.equal(r3.kept.length, 1);
  assert.equal(r3.kept[0].tab, 'tab-2');
});
