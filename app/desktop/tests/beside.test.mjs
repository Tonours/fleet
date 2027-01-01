import assert from 'node:assert/strict';
import { test } from 'node:test';
import { movement, threadOf } from '../src/beside.ts';

test('a request that only names who asks has the thread of that name, when one alone at work has it', () => {
  const thread = (id, project, slug) => ({ id, project, slug });
  const missions = [
    { members: [thread('t1', 'portail', 'ci'), thread('t2', 'portail', 'menus')] },
    { members: [thread('t3', 'outils', 'ci'), thread('t4', 'portail', 'menus')] },
    { members: [{ ...thread('t5', 'portail', 'ci'), state: 'resolved' }] },
  ];
  assert.equal(threadOf('portail/ci', missions), 't1');
  assert.equal(threadOf('outils/ci', missions), 't3');
  for (const name of ['ci', 'portail/menus', 'portail/export', undefined]) assert.equal(threadOf(name, missions), null, name);
});

test('an agent that failed, or whose work is done, keeps its question: no other one can take its name', () => {
  for (const ended of [{ state: 'failed' }, { state: 'working', stage: 'done' }])
    assert.equal(threadOf('portail/ci', [{ members: [{ id: 't1', project: 'portail', slug: 'ci', ...ended }] }]), 't1');
});

test('a subject moved when its state, its step, its note, its result or its PR changed, not with each tool', () => {
  const member = {
    id: 'ci',
    session: 's1',
    state: 'working',
    stage: 'progress',
    fact: 'Working · last tool Bash 1m ago',
    note: null,
    wake: null,
    pane: { agent: 'Iris', harness: 'claude', state: 'working' },
    activity: { tool: 'Bash', at: '2026-12-24T09:00:00Z', stalled: false },
    work: { phase: 'code', nextStep: 'Écrire le test', correction: null, observed: 1, dependencies: [] },
    success: { source: 'ci', reference: 'run-1', revision: 'abc', label: 'CI', completed: 1, observed: 2 },
    pr: { number: 12, state: 'OPEN', url: null },
  };
  const now = movement(member);
  for (const [what, change] of [
    ['its last tool', { activity: { ...member.activity, tool: 'Read', at: '2026-12-24T09:04:00Z' } }],
    ['the age in its fact', { fact: 'Working · last tool Bash 2m ago' }],
    ['the time of its result', { success: { ...member.success, observed: 9 } }],
    ['the time of its step', { work: { ...member.work, observed: 9 } }],
  ])
    assert.equal(movement({ ...member, ...change }), now, what);
  for (const [what, change] of [
    ['a new session', { session: 's2' }],
    ['blocked', { state: 'blocked' }],
    ['its stage', { stage: 'review' }],
    ['the end of its turn', { pane: { ...member.pane, state: 'idle' } }],
    ['no terminal left', { pane: null }],
    ['silent', { activity: { ...member.activity, stalled: true } }],
    ['its note', { note: 'Le test est écrit.' }],
    ['its phase', { work: { ...member.work, phase: 'tests' } }],
    ['its next step', { work: { ...member.work, nextStep: 'Lancer la CI' } }],
    ['its result', { success: { ...member.success, revision: 'def' } }],
    ['its PR', { pr: { ...member.pr, state: 'MERGED' } }],
    ['no PR left', { pr: null }],
  ])
    assert.notEqual(movement({ ...member, ...change }), now, what);
});
