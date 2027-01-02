import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  agentDraftOffer,
  draftBinding,
  draftCountLabel,
  draftFileBadge,
  draftFileNotice,
  draftLineTotals,
  draftProblemMessage,
  hasDraftPageDrift,
  interpretDraftChangeReply,
  isAgentDraftGone,
  isOrderDraftGone,
  mergeDraftPage,
  orderDraftOffer,
  syncDraftOpenRows,
} from '../src/draftChanges.ts';

const baseSha = 'a'.repeat(40);
const headSha = 'b'.repeat(40);
const baseTally = {
  ms: {},
  plans: 0,
  versions: 0,
  logic: 0,
  threat: 0,
  failed: 0,
  high: 0,
  wakes: 0,
  stalls: 0,
  retries: 0,
};

const sampleFile = (over = {}) => ({
  path: 'src/app.ts',
  previousPath: null,
  status: 'modified',
  additions: 4,
  deletions: 1,
  partial: false,
  patch: '@@ -1 +1,4 @@\n-a\n+b',
  binary: false,
  tooLarge: false,
  secret: false,
  ...over,
});

test('orderDraftOffer requires agentChange capability and distinguishes pre-push, mending, question, restart and closed orders', () => {
  const prePush = {
    closedAt: null,
    phase: 'building',
    who: 'agent',
    thread: 'working',
    threadId: 't-local',
    pr: null,
    tally: baseTally,
  };
  assert.equal(orderDraftOffer({ agentChange: false }, prePush), null);
  assert.equal(orderDraftOffer({}, prePush), null);
  assert.deepEqual(orderDraftOffer({ agentChange: true }, prePush), { thread: 't-local', mode: 'primary' });

  // Agent still starting has no draft offer yet.
  assert.equal(
    orderDraftOffer({ agentChange: true }, { ...prePush, phase: 'planning', who: 'fleet', thread: 'starting' }),
    null,
  );
  assert.equal(orderDraftOffer({ agentChange: true }, { ...prePush, thread: null }), null);

  // Published version with agent writing next version: discreet secondary offer.
  const published = {
    ...prePush,
    phase: 'reviewing',
    pr: { number: 12, url: 'https://github.com/atelier/portail/pull/12', weakened: [] },
    tally: { ...baseTally, versions: 1 },
  };
  assert.deepEqual(orderDraftOffer({ agentChange: true }, published), { thread: 't-local', mode: 'secondary' });

  // Published version with agent asking a question or daemon restarting while mending: keeps secondary offer.
  assert.deepEqual(
    orderDraftOffer(
      { agentChange: true },
      { ...published, who: 'fleet', thread: 'blocked', action: 'the Chief answers its question, or hands it to you: `fleet context --question q1`' },
    ),
    { thread: 't-local', mode: 'secondary' },
  );
  assert.deepEqual(
    orderDraftOffer(
      { agentChange: true },
      { ...published, who: 'owner', thread: 'blocked', action: 'answer its question: `fleet context --question q1`' },
    ),
    { thread: 't-local', mode: 'secondary' },
  );
  assert.deepEqual(
    orderDraftOffer(
      { agentChange: true },
      { ...published, who: 'fleet', stale: true, action: 'reads the PR again after its start' },
    ),
    { thread: 't-local', mode: 'secondary' },
  );

  // Published version waiting on GitHub, Fleet or owner merge: no draft offer.
  assert.equal(orderDraftOffer({ agentChange: true }, { ...published, who: 'github', phase: 'checking' }), null);
  assert.equal(orderDraftOffer({ agentChange: true }, { ...published, who: 'fleet', phase: 'reviewing' }), null);
  assert.equal(orderDraftOffer({ agentChange: true }, { ...published, who: 'owner', phase: 'ready' }), null);

  // Closed order: never offered.
  assert.equal(orderDraftOffer({ agentChange: true }, { ...prePush, closedAt: 123456 }), null);
});

test('agentDraftOffer requires agentChange and a worktree branch, respecting kept on resolved threads', () => {
  const withWorktree = { id: 't1', state: 'working', branch: 'fleet/t1-demo', kept: false };
  assert.equal(agentDraftOffer({ agentChange: false }, withWorktree, false), null);
  assert.deepEqual(agentDraftOffer({ agentChange: true }, withWorktree, false), { thread: 't1', mode: 'primary' });
  assert.deepEqual(agentDraftOffer({ agentChange: true }, withWorktree, true), { thread: 't1', mode: 'secondary' });

  // Discussion thread (branch null/absent) has no worktree.
  assert.equal(agentDraftOffer({ agentChange: true }, { ...withWorktree, branch: null }, false), null);
  assert.equal(agentDraftOffer({ agentChange: true }, { id: 't1', state: 'working' }, false), null);

  // Starting thread has no draft offer yet.
  assert.equal(agentDraftOffer({ agentChange: true }, { ...withWorktree, state: 'starting' }, false), null);

  // Resolved thread offers draft only when its worktree was kept.
  assert.equal(agentDraftOffer({ agentChange: true }, { ...withWorktree, state: 'resolved', kept: false }, false), null);
  assert.deepEqual(
    agentDraftOffer({ agentChange: true }, { ...withWorktree, state: 'resolved', kept: true }, false),
    { thread: 't1', mode: 'primary' },
  );

  // Board-derived gone detection requires zero daemon requests.
  assert.equal(isAgentDraftGone(withWorktree), false);
  assert.equal(isAgentDraftGone({ ...withWorktree, state: 'resolved', kept: true }), false);
  assert.equal(isAgentDraftGone({ ...withWorktree, state: 'resolved', kept: false }), true);
  assert.equal(isAgentDraftGone({ ...withWorktree, branch: null }), true);

  assert.equal(
    isOrderDraftGone({ closedAt: null, thread: 'working', threadId: 't1' }, withWorktree),
    false,
  );
  assert.equal(
    isOrderDraftGone({ closedAt: null, thread: 'working', threadId: 't1' }, undefined),
    false,
  );
  assert.equal(
    isOrderDraftGone({ closedAt: 123456, thread: 'working', threadId: 't1' }, withWorktree),
    true,
  );
  assert.equal(
    isOrderDraftGone({ closedAt: null, thread: null, threadId: null }, undefined),
    true,
  );
  assert.equal(
    isOrderDraftGone({ closedAt: null, thread: 'working', threadId: 't1' }, { ...withWorktree, state: 'resolved', kept: false }),
    true,
  );
});

test('interpretDraftChangeReply validates envelope, page match, sha256/sha1 oids and rejects secret patch leaks', () => {
  const ok = {
    version: 1,
    state: 'ok',
    at: '2026-12-16T07:45:00Z',
    base: baseSha,
    head: headSha,
    uncommitted: true,
    page: 1,
    total: 1,
    more: false,
    partial: false,
    files: [sampleFile()],
  };
  const parsed = interpretDraftChangeReply(ok, 1);
  assert.equal(parsed.kind, 'ok');
  if (parsed.kind === 'ok') {
    assert.equal(parsed.data.files.length, 1);
    assert.equal(parsed.data.uncommitted, true);
  }

  // Wrong page number is rejected.
  assert.equal(interpretDraftChangeReply(ok, 2).kind, 'error');

  // SHA-256 oids are accepted.
  assert.equal(interpretDraftChangeReply({ ...ok, base: 'c'.repeat(64), head: 'd'.repeat(64) }, 1).kind, 'ok');

  // Non-ok typed states pass through cleanly.
  for (const state of ['refused', 'gone', 'unavailable']) {
    assert.deepEqual(interpretDraftChangeReply({ version: 1, state }, 1), { kind: state });
  }

  // Secret file with leaked patch is rejected; secret file without patch zeroes counts defensively.
  assert.equal(
    interpretDraftChangeReply({ ...ok, files: [sampleFile({ secret: true, patch: '@@ -1 +1 @@\n+SECRET' })] }, 1).kind,
    'error',
  );
  const redacted = interpretDraftChangeReply(
    { ...ok, files: [sampleFile({ path: '.env.local', secret: true, patch: null, additions: 5, deletions: 2 })] },
    1,
  );
  assert.equal(redacted.kind, 'ok');
  if (redacted.kind === 'ok') {
    assert.equal(redacted.data.files[0].additions, null);
    assert.equal(redacted.data.files[0].deletions, null);
    assert.equal(redacted.data.files[0].patch, null);
  }
});

test('draftLineTotals, mergeDraftPage, labels, notices and problem messages cover every edge case', () => {
  const f1 = sampleFile({ path: 'a.ts', additions: 10, deletions: 3 });
  const f2 = sampleFile({ path: 'img.png', binary: true, additions: null, deletions: null, patch: null });
  const f3 = sampleFile({ path: '.env', secret: true, additions: null, deletions: null, patch: null });
  const f4 = sampleFile({ path: 'big.json', tooLarge: true, additions: 12000, deletions: 0, patch: null });

  assert.deepEqual(draftLineTotals([f1, f2], 2, false), {
    additions: 10,
    deletions: 3,
    hasCounts: true,
    complete: true,
  });
  assert.deepEqual(draftLineTotals([f1, f3], 2, false), {
    additions: 10,
    deletions: 3,
    hasCounts: true,
    complete: false,
  });
  assert.deepEqual(draftLineTotals([f1], 3, false), {
    additions: 10,
    deletions: 3,
    hasCounts: true,
    complete: false,
  });
  assert.deepEqual(draftLineTotals([f2, f3], 2, false), {
    additions: 0,
    deletions: 0,
    hasCounts: false,
    complete: false,
  });

  const merged = mergeDraftPage([f1, f2], [f2, f3]);
  assert.deepEqual(
    merged.map((f) => f.path),
    ['a.ts', 'img.png', '.env'],
  );

  assert.equal(draftCountLabel(0, false), 'Aucun fichier modifié');
  assert.equal(draftCountLabel(1, false), '1 fichier');
  assert.equal(draftCountLabel(3, true), 'au moins 3 fichiers');

  assert.equal(draftFileBadge(f3), 'secret');
  assert.equal(draftFileBadge(f2), 'binaire');
  assert.equal(draftFileBadge(f4), 'trop long');
  assert.equal(draftFileBadge(sampleFile({ status: 'untracked' })), 'non suivi');

  assert.match(draftFileNotice(f3) ?? '', /nom est affiché/i);
  assert.match(draftFileNotice(f2) ?? '', /binaire/i);
  assert.match(draftFileNotice(f4) ?? '', /trop long/i);
  assert.match(draftFileNotice(sampleFile({ partial: true })) ?? '', /tronqué/i);

  // File-level partial with patch: null means comparison failed (never "sans ligne modifiée").
  const uncomparedRename = sampleFile({
    path: 'a/renamed-unread.ts',
    previousPath: 'old/was.ts',
    status: 'renamed',
    partial: true,
    patch: null,
    additions: null,
    deletions: null,
  });
  assert.match(draftFileNotice(uncomparedRename) ?? '', /pas pu être comparé/i);
  assert.doesNotMatch(draftFileNotice(uncomparedRename) ?? '', /sans ligne modifiée/i);

  const uncomparedCopy = sampleFile({
    path: 'a/copied-unread.ts',
    previousPath: 'old/src.ts',
    status: 'copied',
    partial: true,
    patch: null,
    additions: null,
    deletions: null,
  });
  assert.match(draftFileNotice(uncomparedCopy) ?? '', /pas pu être comparé/i);
  assert.doesNotMatch(draftFileNotice(uncomparedCopy) ?? '', /sans ligne modifiée/i);

  const pureRename = sampleFile({
    path: 'a/pure-rename.ts',
    previousPath: 'old/pure.ts',
    status: 'renamed',
    partial: false,
    patch: null,
    additions: 0,
    deletions: 0,
  });
  assert.match(draftFileNotice(pureRename) ?? '', /sans ligne modifiée/i);

  const modeOnly = sampleFile({
    path: 'd/chmod.sh',
    status: 'modified',
    partial: true,
    patch: null,
    additions: 0,
    deletions: 0,
  });
  assert.match(draftFileNotice(modeOnly) ?? '', /pas pu être comparé/i);
  assert.equal(draftFileBadge(modeOnly), 'non comparé');

  assert.notEqual(draftBinding('local', 'e1', 't1'), draftBinding('local', 'e2', 't1'));
  assert.notEqual(draftBinding('local', 'e1', 't1'), draftBinding('local', 'e1', 't2'));
  for (const kind of ['refused', 'gone', 'unavailable', 'error']) {
    assert.ok(draftProblemMessage(kind).length > 10);
  }
  assert.match(draftProblemMessage('unavailable'), /démarre peut-être encore/);
  assert.match(draftProblemMessage('unavailable', { remote: true }), /injoignable.*Fleet est trop ancien/);
  assert.match(draftProblemMessage('error', { error: 'tooLarge' }), /trop volumineux/i);
});

test('hasDraftPageDrift detects head, base, total, overlap and count mismatches between pages', () => {
  const f1 = sampleFile({ path: 'src/a.ts' });
  const f2 = sampleFile({ path: 'src/b.ts' });
  const f3 = sampleFile({ path: 'src/c.ts' });
  const current = { base: baseSha, head: headSha, total: 3, files: [f1, f2] };

  assert.equal(hasDraftPageDrift(current, { base: baseSha, head: headSha, total: 3, more: false, files: [f3] }), false);
  assert.equal(hasDraftPageDrift(current, { base: 'c'.repeat(40), head: headSha, total: 3, more: false, files: [f3] }), true);
  assert.equal(hasDraftPageDrift(current, { base: baseSha, head: 'd'.repeat(40), total: 3, more: false, files: [f3] }), true);
  assert.equal(hasDraftPageDrift(current, { base: baseSha, head: headSha, total: 4, more: false, files: [f3] }), true);
  assert.equal(hasDraftPageDrift(current, { base: baseSha, head: headSha, total: 3, more: false, files: [f2] }), true);
  assert.equal(hasDraftPageDrift(current, { base: baseSha, head: headSha, total: 3, more: true, files: [] }), true);
  assert.equal(hasDraftPageDrift(current, { base: baseSha, head: headSha, total: 3, more: false, files: [] }), true);
});

test('syncDraftOpenRows opens newly created folders containing open files and prunes vanished folders', () => {
  const flat12 = Array.from({ length: 12 }, (_, i) => sampleFile({ path: `src/mod/f-${String(i + 1).padStart(2, '0')}.ts` }));
  const grouped13 = [...flat12, sampleFile({ path: 'src/mod/f-13.ts' })];
  const initial = new Map([
    ['src/mod/f-01.ts', true],
    ['src/mod/f-05.ts', true],
  ]);

  const afterGrow = syncDraftOpenRows(initial, grouped13, 13);
  assert.equal(afterGrow.get('src/mod/'), true);
  assert.equal(afterGrow.get('src/mod/f-01.ts'), true);
  assert.equal(afterGrow.get('src/mod/f-05.ts'), true);

  // Explicit folder collapse by the user is respected while folder grouping remains.
  const userCollapsed = new Map(afterGrow);
  userCollapsed.set('src/mod/', false);
  const stayedCollapsed = syncDraftOpenRows(userCollapsed, grouped13, 13);
  assert.equal(stayedCollapsed.get('src/mod/'), false);

  // When grouping disappears, stale folder keys are pruned while open files stay open.
  const afterShrink = syncDraftOpenRows(afterGrow, flat12, 12);
  assert.equal(afterShrink.has('src/mod/'), false);
  assert.equal(afterShrink.get('src/mod/f-01.ts'), true);
  assert.equal(afterShrink.get('src/mod/f-05.ts'), true);
});
