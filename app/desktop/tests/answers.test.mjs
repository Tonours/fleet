import assert from 'node:assert/strict';
import { test } from 'node:test';
import { weave } from '../src/answers.ts';
import { answersOf, decidedOf } from '../src/dialogue.ts';

const minute = (n) => Date.UTC(2026, 11, 24, 8, n);
const turn = (seq, sent) => ({ seq, operation: `op-${seq}`, sent: minute(sent) });
const answer = (id, at, more) => ({
  id,
  at: new Date(minute(at)).toISOString(),
  thread: 't1',
  asker: 'export-csv',
  question: 'Virgule ou point-virgule ?',
  answer: 'Un point-virgule.',
  state: 'delivered',
  ...more,
});
/** What a page shows, as `t<seq>` for a turn and its id for an answer. */
const shown = (page, mine, until, cleared) =>
  weave({ more: false, ...page }, mine, until, cleared).map((x) => ('turn' in x ? `t${x.turn.seq}` : x.answer.id));

test('an answer takes its place between two turns, by its time', () => {
  const turns = [turn(1, 10), turn(2, 20), turn(3, 30)];
  const answers = [answer('a', 15), answer('b', 16), answer('c', 40)];
  assert.deepEqual(shown({ turns, answers }), ['t1', 'a', 'b', 't2', 't3', 'c']);
  assert.deepEqual(shown({ turns, answers: answers.toReversed() }), ['t1', 'a', 'b', 't2', 't3', 'c'], 'in any order');
  assert.deepEqual(shown({ turns, answers: [answer('a', 20)] }), ['t1', 't2', 'a', 't3'], 'a page starts with its turn');
});

test('an answer given before the first turn, or without any turn, still shows', () => {
  assert.deepEqual(shown({ turns: [turn(1, 10)], answers: [answer('a', 5)] }), ['a', 't1']);
  assert.deepEqual(shown({ turns: [], answers: [answer('a', 5)] }), ['a']);
  assert.deepEqual(shown({ turns: [] }), []);
  assert.deepEqual(shown({ turns: [], more: true }, [given('a', 5)]), ['a']);
});

/** An answer of this window: the whole text, and what became of it after the last one of a decision. */
const given = (id, at, more) => ({ ...answer(id, at), decision: id, receipt: null, ...more });
const receipt = (...recipients) => ({ recipients: recipients.map((state, i) => ({ thread: `t${i}`, state })) });

test('the copy of the daemon adds no second exchange, and changes no word of the one that shows', () => {
  const turns = [turn(1, 10), turn(2, 20)];
  const mine = [given('a', 15, { asker: 'client/export-csv', receipt: receipt('pending') }), given('b', 25)];
  assert.deepEqual(shown({ turns }, mine), ['t1', 'a', 't2', 'b']);
  const page = { turns, more: false, answers: [answer('a', 15, { question: 'Virgule…' })] };
  assert.deepEqual(shown(page, mine), ['t1', 'a', 't2', 'b']);
  assert.deepEqual(weave(page, mine), weave({ turns, more: false }, mine));
});

test('the copy of the daemon brings the words of an answer found again without them', () => {
  const lost = { thread: null, asker: null, question: null, answer: null };
  const mine = [given('linked', 15, { ...lost, receipt: receipt('delivered', 'pending') })];
  assert.deepEqual(shown({ turns: [] }, mine), ['linked']);
  const answers = [answer('a', 15), answer('b', 15, { thread: 't2' }), answer('c', 16)];
  const told = weave({ turns: [], more: false, answers }, mine).map((x) => x.answer);
  assert.deepEqual(told.map(({ id, question }) => [id, question]), answers.map(({ id, question }) => [id, question]));
  assert.deepEqual(told.map(({ recipients }) => recipients?.map(({ state }) => state)), [
    undefined,
    ['delivered', 'pending'],
    ['delivered'],
  ]);
  /** A question that is a decision of its own keeps its id. */
  const alone = given('a', 15, { ...lost, receipt: receipt('unreachable') });
  const [{ answer: one }, ...rest] = weave({ turns: [], more: false, answers: [answer('a', 15)] }, [alone]);
  assert.deepEqual([one.question, one.recipients[0].state, rest], ['Virgule ou point-virgule ?', 'unreachable', []]);
});

test('what became of the answers given together is told once, after the last one', () => {
  const mine = [given('a', 15), given('b', 15), given('c', 15, { receipt: receipt('pending') })];
  const page = { turns: [], more: false };
  assert.deepEqual(weave(page, mine).map((x) => x.answer.recipients), [null, null, mine[2].receipt.recipients]);
});

test('without a receipt, what became of an answer is what the daemon says of it', () => {
  const answers = [
    answer('a', 15, { thread: 't2', asker: null, state: 'pending' }),
    answer('b', 15),
    answer('c', 15),
    answer('d', 16, { state: 'unreachable' }),
    answer('a go that no agent waits for', 17, { state: null }),
    answer('a specialist asked', 18, { thread: null, state: null }),
  ];
  const told = (list, mine) => weave({ turns: [], more: false, answers: list }, mine).map((x) => x.answer.recipients);
  assert.deepEqual(told(answers), [
    null,
    null,
    [
      { thread: 't1', label: 'export-csv', state: 'delivered' },
      { thread: 't2', label: undefined, state: 'pending' },
    ],
    [{ thread: 't1', label: 'export-csv', state: 'unreachable' }],
    [],
    [],
  ]);
  const mine = [given('b', 15, { receipt: receipt('delivered', 'delivered') })];
  assert.deepEqual(told(answers.slice(0, 1), mine).at(-1), mine[0].receipt.recipients, 'the receipt of this window goes first');
});

test('answers given together keep the order of their decision, told by this window, by the daemon or by both', () => {
  const order = ['c', 'a', 'b'];
  const answers = order.map((id) => answer(id, 15));
  const mine = order.map((id) => given(id, 15, id === 'b' && { receipt: receipt('delivered') }));
  for (const [page, own] of [[{}, mine], [{ answers }, mine], [{ answers }, []]])
    assert.deepEqual(shown({ turns: [], ...page }, own), order);
  const told = weave({ turns: [], more: false }, mine).map((x) => x.answer.recipients);
  assert.deepEqual(told, [null, null, mine[2].receipt.recipients], 'what became of them comes last');
});

test('an answer of this session shows on one page only', () => {
  const mine = [given('old', 5), given('edge', 30), given('new', 35)];
  const newest = { turns: [turn(3, 30), turn(4, 40)], more: true };
  const older = { turns: [turn(1, 10), turn(2, 20)], more: false };
  assert.deepEqual(shown(newest, mine), ['t3', 'edge', 'new', 't4']);
  assert.deepEqual(shown(older, mine, minute(30)), ['old', 't1', 't2']);
});

test('an answer given after a clear stays when a message follows it, and none given before comes back', () => {
  const page = { turns: [turn(8, 10), turn(9, 20), turn(10, 40)], more: true };
  const all = [given('old', 5), given('between', 15), given('last', 25), given('a', 30)];
  const cleared = { seq: 9, at: minute(25) };
  for (const [who, held, mine] of [
    ['this window', page, all],
    ['the daemon', { ...page, answers: all }, []],
  ]) {
    assert.deepEqual(shown(held, mine), ['t8', 'between', 't9', 'last', 'a', 't10'], who);
    assert.deepEqual(shown(held, mine, undefined, cleared), ['a', 't10'], who);
    assert.deepEqual(shown({ ...held, turns: page.turns.slice(0, 2) }, mine, undefined, cleared), ['a'], who);
    assert.deepEqual(shown(held, mine, undefined, { seq: 9, at: 0 }), ['last', 'a', 't10'], 'the mark of an older app');
  }
});

test('a page that does not hold its promise loses its answers, never its turns', () => {
  const answers = [answer('a', 5)];
  assert.equal(answersOf(answers), answers);
  assert.equal(answersOf(undefined), undefined);
  for (const edit of [
    { id: '' },
    { id: 'x'.repeat(129) },
    { id: 4 },
    { at: 'yesterday' },
    { at: null },
    { thread: '' },
    { asker: 3 },
    { question: null },
    { question: 'x'.repeat(2001) },
    { answer: undefined },
    { state: undefined },
    { state: 'committed' },
  ])
    assert.equal(answersOf([answer('a', 5, edit)]), undefined, JSON.stringify(edit));
  for (const state of ['delivered', 'pending', 'unreachable', null]) assert.ok(answersOf([answer('a', 5, { state })]), state);
  assert.ok(answersOf([answer('x'.repeat(128), 5, { thread: null, asker: null, question: '🙂'.repeat(2000) })]));
  assert.equal(answersOf([answer('a', 5), answer('a', 6)]), undefined);
  assert.equal(answersOf({ 0: answer('a', 5) }), undefined);
  const many = Array.from({ length: 51 }, (_, i) => answer(`a${i}`, 5));
  assert.equal(answersOf(many), undefined);
  assert.equal(answersOf(many.slice(1)).length, 50);
  assert.equal(answersOf([null]), undefined);
});

test('what was decided is one closed list and one count', () => {
  const item = answer('a', 5, { by: 'chief', why: null });
  const decided = { proposals: 4, items: [item, { ...item, id: 'b', by: 'coordinator', why: 'Un lien se partage.' }] };
  assert.equal(decidedOf(decided), decided);
  assert.ok(decidedOf({ proposals: 0, items: [] }));
  assert.equal(decidedOf(undefined), undefined);
  for (const wrong of [
    null,
    { items: [item] },
    { proposals: -1, items: [] },
    { proposals: 1.5, items: [] },
    { proposals: 0 },
    { proposals: 0, items: [{ ...item, by: 'owner' }] },
    { proposals: 0, items: [{ ...item, why: undefined }] },
    { proposals: 0, items: [{ ...item, why: 'x'.repeat(2001) }] },
    { proposals: 0, items: [{ ...item, question: 4 }] },
  ])
    assert.equal(decidedOf(wrong), undefined, JSON.stringify(wrong));
});
