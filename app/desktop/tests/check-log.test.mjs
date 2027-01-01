import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  canReadCheckName,
  checkLogKey,
  checkLogText,
  interpretCheckLogReply,
  isFailedCheckStatus,
  isFullSha,
  MAX_CHECK_NAME_BYTES,
  orderCheckTarget,
  pullCheckTarget,
  resolveCheckLogLink,
  safeCheckUrl,
} from '../src/checkLogs.ts';

const head = 'a'.repeat(40);
const otherHead = 'b'.repeat(40);

test('recognizes failed GitHub check statuses and valid commit SHAs', () => {
  for (const status of ['FAILURE', 'ERROR', 'TIMED_OUT', 'STARTUP_FAILURE', 'ACTION_REQUIRED']) {
    assert.equal(isFailedCheckStatus(status), true, status);
  }
  for (const status of ['SUCCESS', 'IN_PROGRESS', 'QUEUED', 'SKIPPED', 'CANCELLED', 'NEUTRAL']) {
    assert.equal(isFailedCheckStatus(status), false, status);
  }
  assert.equal(isFullSha(head), true);
  assert.equal(isFullSha('a'.repeat(39)), false);
  assert.equal(isFullSha('g'.repeat(40)), false);
  assert.equal(isFullSha(null), false);
});

test('bounds check names to the protocol UTF-8 byte limit', () => {
  assert.equal(canReadCheckName(''), false);
  assert.equal(canReadCheckName('tests'), true);
  assert.equal(canReadCheckName('a'.repeat(MAX_CHECK_NAME_BYTES)), true);
  assert.equal(canReadCheckName('a'.repeat(MAX_CHECK_NAME_BYTES + 1)), false);
  assert.equal(canReadCheckName('é'.repeat(MAX_CHECK_NAME_BYTES / 2)), true);
  assert.equal(canReadCheckName('é'.repeat(MAX_CHECK_NAME_BYTES / 2 + 1)), false);
});

test('derives check log targets from orders only when repo, number and full head match', () => {
  assert.deepEqual(
    orderCheckTarget({ pr: { number: 241, url: 'https://github.com/atelier/portail/pull/241', weakened: [], head } }),
    { repo: 'atelier/portail', number: 241, head },
  );
  assert.equal(orderCheckTarget({ pr: null }), null);
  assert.equal(
    orderCheckTarget({ pr: { number: 241, url: 'https://github.com/atelier/portail/pull/241', weakened: [] } }),
    null,
  );
  assert.equal(
    orderCheckTarget({ pr: { number: 241, url: 'https://github.com/atelier/portail/pull/241', weakened: [], head: 'short' } }),
    null,
  );
  assert.equal(
    orderCheckTarget({ pr: { number: 241, url: 'https://github.com/atelier/portail/pull/999', weakened: [], head } }),
    null,
  );
  assert.equal(
    orderCheckTarget({ pr: { number: 241, url: 'https://example.test/pull/241', weakened: [], head } }),
    null,
  );
});

test('derives pull request targets and cache keys bound to connection, epoch, revision, run url and check', () => {
  const target = pullCheckTarget({ repo: 'atelier/portail', number: 42, head });
  assert.deepEqual(target, { repo: 'atelier/portail', number: 42, head });
  assert.equal(pullCheckTarget({ repo: 'atelier/portail', number: 42, head: null }), null);
  assert.equal(
    checkLogKey({ target: 'local', epoch: 'e1' }, target, 'tests', 'https://github.com/atelier/portail/actions/runs/77/job/88'),
    checkLogKey({ target: 'local', epoch: 'e1' }, { ...target, repo: 'Atelier/Portail' }, 'tests', 'https://github.com/atelier/portail/actions/runs/77/job/88'),
  );
  assert.notEqual(
    checkLogKey({ target: 'local', epoch: 'e1' }, target, 'tests', 'https://github.com/atelier/portail/actions/runs/77/job/88'),
    checkLogKey({ target: 'local', epoch: 'e1' }, target, 'tests', 'https://github.com/atelier/portail/actions/runs/77/job/99'),
  );
  assert.notEqual(
    checkLogKey({ target: 'local', epoch: 'e1' }, target, 'tests'),
    checkLogKey({ target: 'local', epoch: 'e1' }, { ...target, head: otherHead }, 'tests'),
  );
  assert.notEqual(
    checkLogKey({ target: 'local', epoch: 'e1' }, target, 'tests'),
    checkLogKey({ target: 'local', epoch: 'e2' }, target, 'tests'),
  );
});

test('interprets every protocol state, rejects mismatched head revisions, ignores base moves, and exposes bidi marks visibly', () => {
  const target = { repo: 'atelier/portail', number: 42, head };
  const sampleLog = {
    name: 'tests',
    status: 'FAILURE',
    url: 'https://github.com/atelier/portail/actions/runs/10/job/20',
    actions: true,
    step: 'Run \u202Etests',
    failedSteps: ['Run \u202Etests'],
    lines: ['line 1', 'evil\u202Eline'],
    truncated: true,
  };

  const ready = interpretCheckLogReply({ state: 'ok', head, base: 'd'.repeat(40), log: sampleLog }, target);
  assert.equal(ready.kind, 'ready');
  if (ready.kind === 'ready') {
    assert.equal(ready.log.step, 'Run [U+202E]tests');
    assert.deepEqual(ready.log.lines, ['line 1', 'evil[U+202E]line']);
    assert.equal(checkLogText(ready.log.lines), 'line 1\nevil[U+202E]line');
  }

  assert.equal(
    interpretCheckLogReply({ state: 'ok', head, log: { ...sampleLog, actions: false, lines: [] } }, target).kind,
    'no-actions',
  );
  assert.equal(
    interpretCheckLogReply({ state: 'ok', head, log: { ...sampleLog, lines: [] } }, target).kind,
    'empty',
  );
  assert.deepEqual(interpretCheckLogReply({ state: 'changed' }, target), { kind: 'changed' });
  assert.deepEqual(interpretCheckLogReply({ state: 'ok', head: otherHead, log: sampleLog }, target), {
    kind: 'changed',
  });
  assert.deepEqual(interpretCheckLogReply({ state: 'refused' }, target), { kind: 'refused' });
  assert.deepEqual(interpretCheckLogReply({ state: 'unavailable' }, target), {
    kind: 'unavailable',
    offline: false,
  });
  assert.deepEqual(interpretCheckLogReply({ state: 'ok', head }, target), {
    kind: 'unavailable',
    offline: false,
  });
});

test('resolves panel link and mismatch across same-named checks and dead-end states', () => {
  assert.equal(safeCheckUrl('https://github.com/a/b'), 'https://github.com/a/b');
  assert.equal(safeCheckUrl('javascript:alert(1)'), null);
  assert.equal(safeCheckUrl('https://user:pass@github.com/a/b'), null);
  assert.equal(safeCheckUrl(null), null);

  const job88 = 'https://github.com/atelier/portail/actions/runs/77/job/88';
  const job80 = 'https://github.com/atelier/portail/actions/runs/76/job/80';
  const prChecks = 'https://github.com/atelier/portail/pull/241/checks';
  const readyState = {
    kind: 'ready',
    log: { url: job88, actions: true, step: 'Test', failedSteps: ['Test'], lines: ['err'], truncated: false },
  };
  const noActionsState = {
    kind: 'no-actions',
    log: { url: 'https://ci.example.com/2', actions: false, step: null, failedSteps: [], lines: [], truncated: false },
  };
  assert.deepEqual(resolveCheckLogLink(readyState, job88, true), { url: job88, mismatch: null });
  assert.deepEqual(resolveCheckLogLink(readyState, job80, true), { url: job80, mismatch: 'other' });
  assert.deepEqual(resolveCheckLogLink(readyState, job80, false), { url: job88, mismatch: null });
  assert.deepEqual(resolveCheckLogLink(readyState, null, true, prChecks), { url: job88, mismatch: 'ambiguous' });
  assert.deepEqual(resolveCheckLogLink(readyState, null, false, prChecks), { url: job88, mismatch: null });
  assert.deepEqual(resolveCheckLogLink(noActionsState, 'https://ci.example.com/1', true), {
    url: 'https://ci.example.com/1',
    mismatch: null,
  });
  assert.deepEqual(resolveCheckLogLink({ kind: 'unavailable', offline: true }, job80, false), { url: job80, mismatch: null });
  assert.deepEqual(resolveCheckLogLink({ kind: 'unavailable', offline: true }, null, false, prChecks), {
    url: prChecks,
    mismatch: null,
  });
  assert.deepEqual(resolveCheckLogLink({ kind: 'refused' }, job80, false), { url: job80, mismatch: null });
  assert.deepEqual(resolveCheckLogLink({ kind: 'refused' }, null, false, prChecks), { url: prChecks, mismatch: null });
  assert.deepEqual(resolveCheckLogLink({ kind: 'changed' }, job80, false), { url: job80, mismatch: null });
  assert.deepEqual(resolveCheckLogLink({ kind: 'loading' }, job80, false), { url: job80, mismatch: null });
  assert.deepEqual(resolveCheckLogLink({ kind: 'loading' }, null, false, prChecks), { url: prChecks, mismatch: null });
  assert.deepEqual(resolveCheckLogLink(readyState, 'javascript:alert(1)', false), { url: job88, mismatch: null });
});
