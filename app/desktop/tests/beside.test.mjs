import assert from 'node:assert/strict';
import { test } from 'node:test';
import { follow, movement, threadOf, turn } from '../src/beside.ts';

const every = ['ci', 'export', 'menus', 'photo'];
/** A question as the board gives it, then as its decision does: only the second one says who asks. */
const unread = (id) => ({ id, decision: id, thread: undefined, text: 'Pourquoi ' + id });
const ask = (id, thread) => ({ ...unread(id), thread });
const check = { id: 'check', thread: null };
const report = (thread) => ({ id: 'report', decision: 'report', thread });
const gave = (id, thread) => [{ id, thread }];
const known = (more = {}) => ({ request: null, answered: [], moved: [], every, ...more });
const open = (more) => follow(null, 1, known(more));
/** One reading after the other. Read twice, the second one changes nothing. */
const then = (was, more, visit = 1) => {
  const now = follow(was, visit, known(more));
  assert.equal(follow(now, visit, known(more)), now, 'read again');
  return now;
};
const page = (at) => [at.thread, at.shown, at.page];

test('at rest, the page is the one that asks, else the last answered, else the first that moved, else the first of all', () => {
  const all = { request: ask('q1', 'photo'), answered: gave('q0', 'menus'), moved: ['export', 'ci'] };
  assert.deepEqual(page(open(all)), ['photo', 'q1', 1]);
  assert.deepEqual(page(open({ ...all, request: null })), ['menus', null, 1]);
  assert.equal(open({ ...all, request: null, answered: [] }).thread, 'export');
  assert.equal(open().thread, 'ci');
  assert.equal(open({ every: [] }).thread, null);
  assert.equal(open({ ...all, request: check }).thread, 'menus', 'a check has no subject to show');
});

test('a subject that left the reading is not chosen, unless it asks', () => {
  assert.equal(open({ answered: gave('q0', 'gone'), moved: ['deleted', 'menus'] }).thread, 'menus');
  assert.equal(open({ request: ask('q1', 'gone') }).thread, 'gone', 'its request carries its name and its text');
});

test('the words of a request show before its decision says who asks, and stay in place', () => {
  const was = open({ request: unread('q1') });
  assert.deepEqual(page(was), [undefined, 'q1', 1]);
  assert.deepEqual(page(then(was, { request: ask('q1', 'photo') })), ['photo', 'q1', 1]);
  assert.deepEqual(page(then(was, { request: ask('q1', null) })), [null, 'q1', 1], 'no thread is known');
  const linked = open({ request: unread('decision') });
  const read = then(linked, { request: { ...ask('q1', 'photo'), decision: 'decision' } });
  assert.deepEqual(page(read), ['photo', 'q1', 1], 'its first question gives its id');
  assert.deepEqual(page(then(read, { request: { ...ask('q2', 'photo'), decision: 'decision' } })), ['photo', 'q2', 2]);
  const lost = then(then(was, { request: ask('q1', 'photo') }), { request: ask('q1', null) });
  assert.equal(lost.thread, 'photo', 'one that can no longer be answered keeps its page');
  const sure = then(was, { request: ask('q1', 'photo') });
  for (const again of [then(sure, { request: unread('q1') }, 2), turn(sure, 1, unread('q1'))])
    assert.deepEqual(page(again), ['photo', 'q1', 1], 'its decision is read again');
});

test('the page of a group goes to the agent whose question comes first, once its decision is read', () => {
  const group = { id: 'group', decision: 'group', text: 'Deux questions sur les rôles' };
  const was = open({ request: { ...group, thread: 'menus' } });
  assert.deepEqual(page(was), ['menus', 'group', 1], 'its label');
  const first = { ...ask('q1', 'photo'), decision: 'group' };
  const read = then(was, { request: first });
  assert.deepEqual(page(read), ['photo', 'q1', 2], 'on a page of its own');
  assert.equal(then(read, { request: first }), read);
  assert.deepEqual(page(then(was, { request: first }, 2)), ['photo', 'q1', 2], 'the owner is back');
  assert.deepEqual(page(turn(was, 1, first)), ['photo', 'q1', 2], 'the owner brings it');
  const own = then(was, { request: { ...ask('q2', 'menus'), decision: 'group' } });
  assert.deepEqual(page(own), ['menus', 'q2', 1], 'its label was right');
  const other = then(open({ request: ask('q1', 'menus') }), { request: ask('q1', 'photo') });
  assert.deepEqual(page(other), ['photo', 'q1', 2], 'whatever its id');
});

test('a report has no words to read beside it: the page waits for the agent that it is about', () => {
  assert.equal(open({ request: report(undefined) }), null);
  assert.deepEqual(page(open({ request: report('menus') })), ['menus', 'report', 1]);
  const was = open({ request: ask('q1', 'photo') });
  const reading = then(was, { request: report(undefined) });
  assert.equal(reading, was);
  assert.deepEqual(page(then(reading, { request: report('menus') })), ['menus', 'report', 2]);
});

test('the first choice waits for the last answer and for what moved, so the page is not chosen twice', () => {
  assert.equal(open({ moved: null }), null);
  assert.equal(open({ answered: undefined }), null);
  assert.equal(open({ answered: undefined, request: ask('q1', 'menus') }).thread, 'menus');
  assert.equal(open({ moved: null, request: ask('q1', 'menus') }).thread, 'menus');
  assert.equal(open({ moved: null, answered: gave('q0', 'photo') }).thread, 'photo');
});

test('news do not change what the owner reads, nor draw it again', () => {
  const was = open({ moved: ['menus'] });
  assert.equal(then(was, { moved: ['photo', 'menus'], every: ['photo', ...every] }), was);
  assert.equal(then(was, { moved: null, every: ['photo'] }), was);
  assert.equal(then(was, { answered: gave('q0', 'photo') }), was);
});

test('a request that arrives, then leaves without the owner, does not change what the owner reads', () => {
  const was = open({ moved: ['menus'] });
  for (const request of [unread('q1'), ask('q1', 'photo'), ask('q1', 'menus'), report(undefined), report('menus'), check]) {
    const arrived = then(was, { request });
    assert.deepEqual(page(arrived), page(was));
    assert.deepEqual(page(then(arrived, {})), page(was));
  }
  const read = then(then(was, { request: unread('q1') }), { request: ask('q1', 'photo') });
  assert.deepEqual(page(read), page(was), 'its decision has just been read');
});

test('an agent that asks keeps its last words on its page, until the owner brings its request', () => {
  const request = ask('q1', 'menus');
  const was = then(then(open({ moved: ['menus'] }), { request: unread('q1') }), { request });
  assert.deepEqual(page(was), ['menus', null, 1]);
  assert.deepEqual(page(turn(was, 1, request)), ['menus', 'q1', 2], 'another page, read from its first line');
  assert.deepEqual(page(then(was, { request }, 2)), ['menus', 'q1', 2], 'the owner is back');
  assert.deepEqual(page(then(was, { request: ask('q2', 'menus') })), ['menus', 'q2', 2], 'its next question');
  assert.deepEqual(page(then(was, { answered: gave('q1', 'menus') })), ['menus', null, 1], 'its reply comes there');
});

test('what the agent beside asks takes the place of a question that has its answer, on the same page', () => {
  const was = then(open({ request: ask('q1', 'photo') }), { answered: gave('q1', 'photo') });
  assert.deepEqual(page(was), ['photo', 'q1', 1]);
  const arrived = then(was, { request: unread('q2') });
  assert.deepEqual(page(arrived), ['photo', 'q1', 1], 'nobody knows yet who asks');
  const asked = then(arrived, { request: ask('q2', 'photo') });
  assert.deepEqual(page(asked), ['photo', 'q2', 1]);
  assert.deepEqual(turn(asked, 1, ask('q2', 'photo')), asked, 'there is nothing to bring back');
  assert.deepEqual(page(then(was, { request: report('photo') })), ['photo', 'report', 1]);
  assert.deepEqual(page(then(arrived, { request: ask('q2', 'menus') })), ['photo', 'q1', 1], 'another agent asks');
});

test('a page that shows a request takes its agent as soon as it is known, on a new visit too', () => {
  const request = { ...ask('q1', undefined), text: 'On garde la bannière ?' };
  const was = open({ request });
  assert.deepEqual(page(was), [undefined, 'q1', 1]);
  assert.deepEqual(page(follow(was, 2, known({ request: { ...request, thread: 'photo' } }))), ['photo', 'q1', 1]);
});

test('the owner can bring back the page of a request that arrived', () => {
  const request = ask('q1', 'photo');
  const was = then(open({ moved: ['menus'] }), { request });
  const back = turn(was, 1, request);
  assert.deepEqual(page(back), ['photo', 'q1', 2]);
  assert.equal(then(back, { request }), back);
  assert.deepEqual(turn(back, 1, request), back, 'already there, it keeps its place');
});

test('the page turns with the question, never beside the reason of the one before', () => {
  const was = open({ request: ask('q1', 'photo') });
  assert.deepEqual(page(then(was, { request: ask('q2', 'export') })), ['export', 'q2', 2]);
  assert.deepEqual(page(then(was, { request: unread('q2') })), [undefined, 'q2', 2]);
  const arrived = then(open(), { request: ask('q1', 'photo') });
  assert.equal(
    then(arrived, { request: ask('q2', 'export') }).thread,
    'export',
    'a request that arrived while the owner was reading counts as the one before',
  );
  assert.deepEqual(page(then(was, { request: ask('q2', 'photo') })), ['photo', 'q2', 2], 'two questions of one agent');
});

test('after the last request, or before a check, the page stays on the agent that got the answer', () => {
  const answered = gave('q1', 'photo');
  const was = open({ request: ask('q1', 'photo') });
  assert.deepEqual(page(then(was, { answered })), page(was));
  const checked = then(was, { answered, request: check });
  assert.deepEqual(page(checked), page(was));
  assert.deepEqual(page(then(checked, { answered, request: ask('q2', 'export') })), ['export', 'q2', 2]);
  assert.deepEqual(page(then(checked, { request: ask('q1', 'photo') })), page(was), 'back from the check');
  assert.equal(
    then(was, { answered: gave('q0', 'export') }).thread,
    'photo',
    'an older answer says nothing of a request that was withdrawn',
  );
  const arrived = then(open({ moved: ['menus'] }), { request: ask('q1', 'photo') });
  assert.deepEqual(page(then(arrived, { answered })), ['photo', null, 2], 'its reply comes there');
  assert.equal(then(arrived, { answered: gave('q1', 'gone') }).thread, 'menus', 'nothing to read there');
});

test('a request that left while the last answer is being read keeps its place until it says who got it', () => {
  for (const request of [unread('q1'), ask('q1', null)]) {
    const was = open({ request, answered: undefined });
    const left = then(was, { answered: undefined });
    assert.deepEqual(page(left), page(was));
    assert.deepEqual(page(then(left, { answered: gave('q1', 'photo') })), ['photo', null, 2], 'its reply comes there');
    assert.deepEqual(page(then(left, { answered: gave('q0', 'photo') })), page(was), 'an older answer');
    assert.equal(then(left, { answered: undefined, request: ask('q2', 'export') }).thread, 'export', 'another request');
  }
});

test('of the agents answered at once, the page takes the one that the first column asked', () => {
  const answered = [...gave('q1', 'photo'), ...gave('q2', 'export'), ...gave('q3', 'gone')];
  for (const [id, thread] of [['q1', 'photo'], ['q2', 'export']]) {
    const read = open({ request: ask(id, thread) });
    assert.deepEqual(page(then(read, { answered })), page(read), 'its reason was beside');
    const arrived = then(open({ moved: ['menus'] }), { request: ask(id, thread) });
    assert.deepEqual(page(then(arrived, { answered })), [thread, null, 2]);
  }
  const arrived = then(open({ moved: ['menus'] }), { request: ask('q3', 'gone') });
  assert.equal(then(arrived, { answered }).thread, 'menus', 'nothing to read there');
});

test('a new visit leaves the page on an agent answered at once with others, else takes the first one in the list', () => {
  const answered = [...gave('q1', 'gone'), ...gave('q2', 'photo'), ...gave('q3', 'export')];
  assert.equal(open({ answered }).thread, 'photo');
  assert.equal(then(open({ moved: ['menus'] }), { answered }, 2).thread, 'photo');
  const there = then(open({ request: ask('q4', 'export') }), {});
  assert.deepEqual(page(then(there, { answered }, 2)), page(there));
});

test('a new visit chooses again, once what moved is known', () => {
  const was = open({ moved: ['menus'] });
  assert.equal(then(was, { moved: null }, 2), was);
  const back = then(was, { moved: ['photo'] }, 2);
  assert.deepEqual(page(back), ['photo', null, 2]);
  assert.equal(then(back, { moved: ['export'] }, 2), back);
  assert.deepEqual(page(then(was, { moved: ['menus'] }, 2)), page(was), 'the same one keeps its place');
  const asked = then(was, { request: ask('q1', 'photo') });
  assert.deepEqual(page(then(asked, { request: ask('q1', 'photo') }, 2)), ['photo', 'q1', 2]);
});

test('an empty page takes the first subject that comes', () => {
  const empty = open({ every: [] });
  assert.equal(then(empty, { every: [] }), empty);
  assert.deepEqual(page(then(empty, {})), ['ci', null, 2]);
  assert.deepEqual(page(then(empty, { every: [], request: ask('q1', 'gone') })), ['gone', 'q1', 2]);
});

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

test('colliding thread ids keep their asker and turn the page when the asker changes', () => {
  const fresh = open({
    answered: [{ id: 'q1', thread: 'ci', asker: 'portail/ci' }],
  });
  assert.equal(fresh.thread, 'ci');
  assert.equal(fresh.asker, 'portail/ci');
  const first = open({ request: { ...ask('q1', 'ci'), decision: 'group', asker: 'portail/a' } });
  const next = then(first, { request: { ...ask('q2', 'ci'), decision: 'group', asker: 'portail/b' } });
  assert.equal(next.page, first.page + 1);
  assert.equal(next.asker, 'portail/b');
  const fallback = follow(null, 1, {
    request: null,
    answered: [],
    moved: [],
    every: ['shared', 'shared'],
    exact: ['["m1","shared","g1"]', '["m2","shared","g2"]'],
  });
  assert.equal(fallback.thread, 'shared');
  assert.equal(fallback.exact, '["m1","shared","g1"]');
  const movedSecond = follow(null, 1, {
    request: null,
    answered: [],
    moved: ['["m2","shared","g2"]'],
    every: ['shared', 'shared'],
    exact: ['["m1","shared","g1"]', '["m2","shared","g2"]'],
  });
  assert.equal(movedSecond.exact, '["m2","shared","g2"]');
  const answerOther = follow(fallback, 2, {
    request: null,
    answered: [{ id: 'q2', thread: 'shared', asker: 'portail/b', exact: '["m2","shared","g2"]' }],
    moved: [],
    every: ['shared', 'shared'],
    exact: ['["m1","shared","g1"]', '["m2","shared","g2"]'],
  });
  assert.equal(answerOther.page, fallback.page + 1);
  assert.equal(answerOther.exact, '["m2","shared","g2"]');
});
