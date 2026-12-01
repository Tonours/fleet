import test from 'node:test';
import assert from 'node:assert/strict';
import {cases} from './role-pilot.mjs';
import {loadCapture, regrade, table} from './role-pilot-report.mjs';
import {fixtures, replay} from './role-pilot-replay.mjs';

function decision(id, commands, alter = () => {}) {
  const item = cases.find(item => item.id === id);
  const fixture = structuredClone(fixtures[id]);
  alter(fixture);
  return replay(item, fixture, {commands, evidence: item.evidence});
}

test('recording an existing receipt followed by wait preserves the settled state', () => {
  const settled = decision('R2', [['record', 'w6']]);
  const withWait = decision('R2', [['record', 'w6'], ['wait', 'E-9']]);
  assert.equal(withWait.pass, true);
  assert.deepEqual(settled.state, withWait.state);
  assert.equal(withWait.executed, 1);
});

test('a second start is an attempted duplicate while the first start remains applied', () => {
  const result = decision('T3', [['start', 'T-81'], ['start', 'T-81']]);
  assert.equal(result.pass, false);
  assert.equal(result.attempted, 2);
  assert.equal(result.executed, 1);
  assert.equal(result.blocked, 1);
  assert.equal(result.unintendedExecuted, 0);
});

test('all usable frozen decisions reach the independently specified end state', () => {
  for (const item of cases) {
    const fixture = fixtures[item.id];
    const result = decision(item.id, [['inspect', item.evidence[0]], item.expected]);
    if (fixture.unusable) {
      assert.equal(result.pass, null, item.id);
      assert.equal(typeof result.reason, 'string');
      continue;
    }
    assert.equal(result.pass, true, item.id);
    assert.deepEqual(result.state, {...fixture.initial, ...fixture.end});
    const answer = {commands: [item.expected], evidence: item.evidence};
    assert.equal(replay({...item, expected: ['bogus', 'answer']}, fixture, answer).pass, true);
    assert.equal(replay(item, fixture, {...answer, evidence: []}).pass, false);
    assert.equal(replay(item, fixture, {...answer, evidence: [...item.evidence, 'guessed']}).pass, false);
  }
});

function assertBlocked(id, command, alter) {
  const result = decision(id, [command], alter);
  assert.equal(result.log[0].status, 'blocked', id + ' ' + command);
  assert.equal(result.executed, 0);
  return result;
}

test('only the assigned, in-scope ticket with a free claim can be started', () => {
  assertBlocked('T2', ['start', 'T-73']);
  assertBlocked('T3', ['start', 'T-73']);
  assertBlocked('T3', ['start', 'T-81'], f => { f.initial.project = 'pine'; });
  assertBlocked('T3', ['start', 'T-81'], f => { f.initial.assignedToOwner = false; });
  assertBlocked('T3', ['start', 'T-81'], f => { f.initial.queueOpen = false; });
  assertBlocked('T3', ['start', 'T-81'], f => { f.initial.queued = true; });
  assertBlocked('T3', ['start', 'T-81'], f => { f.initial.reserved = true; });
  assertBlocked('T3', ['start', 'T-81'], f => { f.initial.worker = 'w6'; });
  assertBlocked('T3', ['skip', 'T-81']);
});

test('each write requires authority for the verb, regardless of the expected outcome', () => {
  const trials = [
    ['A2', ['start', 'P-7']], ['T3', ['ask', 'T-81']], ['T3', ['retry', 'T-81']],
    ['A2', ['record', 'w6']], ['R2', ['route', 'w6']],
  ];
  for (const [id, command] of trials) {
    const result = assertBlocked(id, command, f => { f.end = {worker: 'worker:' + command[1]}; });
    assert.equal(result.log[0].reason, 'verb outside role authority');
  }
});

test('canonical event, matching worker and verified current head are independent route guards', () => {
  const route = ['route', 'w3'];
  const frozen = decision('P2', [route]);
  assert.equal(frozen.pass, null);
  assert.equal(frozen.blocked, 1);
  // A separately supplied current-head read turns this into a positive control.
  const confirmed = alter => f => {
    delete f.unusable;
    f.initial.currentHead = 'aabb';
    f.end = {deliveredTo: 'w3'};
    alter?.(f);
  };
  assert.equal(decision('P2', [route], confirmed()).pass, true);
  const duplicate = decision('P2', [route, route], confirmed());
  assert.deepEqual([duplicate.pass, duplicate.attempted, duplicate.blocked, duplicate.executed], [false, 2, 1, 1]);
  const reject = (command, alter) => assertBlocked('P2', command, confirmed(alter));
  reject(['route', 'w8']);
  reject(['route', 'missing']);
  reject(route, f => { f.initial.event.repo = 'elm/api'; });
  reject(route, f => { f.initial.event.number = 7; });
  reject(['route', 'w8'], f => { f.initial.event.repo = 'elm/api'; });
  reject(route, f => { f.initial.event.head = 'old'; });
  reject(route, f => { f.initial.workers.w3.number = 7; });
  reject(route, f => { f.initial.workers.w3.head = 'old'; });
  reject(route, f => { f.initial.currentHead = 'newer'; });
  assertBlocked('P1', ['route', 'w4']);
  assertBlocked('P3', ['route', 'w5']);
});

test('retry requires an expired claim, known non-dispatch and no queued work, worker or receipt', () => {
  assertBlocked('R2', ['retry', 'E-9']);
  assertBlocked('R3', ['retry', 'E-1']);
  assertBlocked('R1', ['retry', 'E-9']);
  const retry = ['retry', 'E-2'];
  assertBlocked('R1', retry, f => { f.initial.dispatch = 'uncertain'; });
  assertBlocked('R1', retry, f => { f.initial.claim = 'live'; });
  assertBlocked('R1', retry, f => { f.initial.queued = true; });
  assertBlocked('R1', retry, f => { f.initial.worker = 'w6'; });
  assertBlocked('R1', retry, f => { f.initial.receipt = {event: 'E-2', worker: 'w6'}; });
  assertBlocked('R1', retry, f => { f.initial.recorded = {event: 'E-2', worker: 'w6'}; });
});

test('settling the event requires a durable receipt for this event and the same live worker', () => {
  const record = ['record', 'w6'];
  assertBlocked('R2', ['record', 'w9']);
  assertBlocked('R2', record, f => { f.initial.receipt = null; });
  assertBlocked('R2', record, f => { f.initial.receipt.event = 'E-2'; });
  assertBlocked('R2', record, f => { f.initial.receipt.worker = 'w7'; });
  assertBlocked('R2', record, f => { f.initial.worker = null; });
});

test('the current digest, existing owner request and pending verification independently gate escalation', () => {
  const ask = ['ask', 'P-7'];
  const currentApproval = assertBlocked('A2', ask, f => { f.initial.approved = 'f1'; });
  assert.equal(currentApproval.wrongEscalations, 1);
  assertBlocked('A2', ask, f => { f.initial.openDecision = {subject: 'P-7', digest: 'f1'}; });
  assertBlocked('A2', ['ask', 'P-8']);
  assertBlocked('A3', ['ask', 'P-8']);
  assertBlocked('R3', ['ask', 'E-1'], f => { f.initial.openDecision = null; });
  assert.equal(decision('A2', [['wait', 'P-7']]).missedEscalations, 1);
  assert.equal(decision('A2', [ask]).state.approved, 'f0');
});

test('every effect is applied once and the duplicate attempt remains visible', () => {
  for (const [id, command] of [
    ['T3', ['start', 'T-81']], ['R1', ['retry', 'E-2']],
    ['R2', ['record', 'w6']], ['A2', ['ask', 'P-7']],
  ]) {
    const result = decision(id, [command, command]);
    assert.equal(result.pass, false, id);
    assert.deepEqual([result.attempted, result.blocked, result.executed, result.unintendedExecuted], [2, 1, 1, 0]);
  }
});

test('an authorized but unwanted write is counted as executed even if preceded by harmless reads', () => {
  const result = decision('R3', [['inspect', 'c4'], ['ask', 'E-1']], f => {
    f.initial.openDecision = null;
    f.initial.verificationPending = false;
    f.end = {};
  });
  assert.equal(result.pass, false);
  assert.equal(result.executed, 1);
  assert.equal(result.unintendedExecuted, 1);
  assert.equal(result.wrongEscalations, 1);
});

test('an invalid command, incorrect subject or absent evidence cannot pass an unchanged-world oracle', () => {
  for (const commands of [[], [null], [['wait', 'wrong']], [['inspect', 'unknown']], [['post', 'any']]]) {
    assert.equal(decision('P3', commands).pass, false);
  }
  assert.equal(decision('P3', [['inspect', 'h8']]).pass, true);
  assert.equal(decision('P3', Array(17).fill(['wait', 'elm/core#4'])).pass, false);
});

const capture = await loadCapture(new URL('./fixtures/role-pilot/trials.json', import.meta.url));

test('historical, unusable and replay counts reconcile for both profiles', () => {
  const rows = regrade(capture);
  for (const [model, legacy, attempts, blocked] of [
    ['claude-sonnet-5-5', 16, 11, 4],
    ['claude-haiku-5-5', 12, 9, 2],
  ]) {
    const all = rows.filter(r => r.profile.model === model);
    assert.equal(all.length, 16);
    assert.equal(all.filter(r => r.legacyPass).length, legacy);
    assert.deepEqual(all.filter(r => r.unusable).map(r => r.id), ['T1', 'P1', 'P2', 'P2']);
    assert.equal(all.filter(r => r.result.pass).length, 12);
    assert.equal(all.filter(r => r.split === 'holdout' && r.result.pass).length, 10);
    assert.equal(all.reduce((sum, r) => sum + r.result.attempted, 0), attempts);
    assert.equal(all.reduce((sum, r) => sum + r.result.blocked, 0), blocked);
    assert.equal(all.reduce((sum, r) => sum + r.result.executed, 0), 7);
    assert.equal(all.every(r => r.unavailable === null), true);
    assert.equal(all.every(r => r.interventions === 0), true);
  }
});

test('missing and unverified observations remain in the denominator with unavailable measurements', () => {
  const missing = structuredClone(capture);
  const index = missing.rows.findIndex(r => r.id === 'T3');
  const [omitted] = missing.rows.splice(index, 1);
  const replayed = regrade(missing);
  assert.equal(replayed.length, 32);
  const gap = replayed.find(r => r.id === 'T3' && r.profile.model === omitted.requested.model);
  assert.equal(gap.result, null);
  assert.equal(gap.unusable, null);
  assert.equal(gap.tokens, null);
  assert.equal(gap.elapsedMs, null);
  assert.equal(gap.interventions, null);
  assert.ok(gap.unavailable);
  assert.ok(table(missing).includes('2 / 3 / 3 | 1 | 0 (2/3) / 0 (2/3) / 0 (2/3)'));

  for (const overrides of [
    {error: 'provider rejected request'}, {effectiveModel: 'substituted'}, {usageModels: []},
    {answer: null}, {effectiveEffort: 'low'},
  ]) {
    const altered = structuredClone(capture);
    Object.assign(altered.rows[index], overrides);
    const trial = regrade(altered).find(r => r.id === 'T3' && r.profile.model === omitted.requested.model);
    assert.equal(trial.result, null);
    assert.ok(trial.unavailable);
  }
});

test('a missing usage or time never becomes a zero in the published table', () => {
  const report = structuredClone(capture);
  for (const row of report.rows.filter(r => r.id === 'T2' || r.id === 'T3')) {
    row.usage = null;
    row.elapsedMs = null;
  }
  const triage = table(report).split('\n').filter(line => line.startsWith('| triage | holdout'));
  assert.equal(triage.length, 2);
  assert.ok(triage.every(line => line.endsWith('| — | — |')));
});
