import assert from 'node:assert/strict';
import { test } from 'node:test';
import { among, lastSent, latest, weave } from '../src/answers.ts';
import { answersOf, decidedOf, movedOf } from '../src/dialogue.ts';

const minute = (n) => Date.UTC(2026, 11, 24, 8, n);
const turn = (seq, sent) => ({ seq, operation: `op-${seq}`, sent: minute(sent) });
const answer = (id, at, more) => ({
  id,
  decision: id,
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
const given = (id, at, more) => ({ ...answer(id, at), receipt: null, ...more });
const receipt = (...recipients) => ({ recipients: recipients.map((state, i) => ({ thread: `t${i}`, state })) });
/** Several questions answered at once. */
const linked = { decision: 'linked' };
/** Found again without its words. */
const lost = { thread: null, asker: null, question: null, answer: null };
/** What became of each answer that shows. */
const states = (page, mine) =>
  weave({ turns: [], more: false, ...page }, mine).map((x) => x.answer.recipients?.map(({ state }) => state));

test('the copy of the daemon adds no second exchange, and changes no word of the one that shows', () => {
  const turns = [turn(1, 10), turn(2, 20)];
  const mine = [given('a', 15, { asker: 'client/export-csv', receipt: receipt('pending') }), given('b', 25)];
  assert.deepEqual(shown({ turns }, mine), ['t1', 'a', 't2', 'b']);
  const page = { turns, more: false, answers: [answer('a', 15, { question: 'Virgule…' })] };
  assert.deepEqual(shown(page, mine), ['t1', 'a', 't2', 'b']);
  assert.deepEqual(weave(page, mine), weave({ turns, more: false }, mine));
});

test('the copy of the daemon brings the words of an answer found again without them', () => {
  const mine = [given('linked', 15, { ...lost, receipt: receipt('delivered', 'pending') })];
  assert.deepEqual(shown({ turns: [] }, mine), ['linked']);
  const answers = [answer('a', 15, linked), answer('b', 15, { ...linked, thread: 't2' }), answer('c', 16)];
  const told = weave({ turns: [], more: false, answers }, mine).map((x) => x.answer);
  assert.deepEqual(told.map(({ id, question }) => [id, question]), answers.map(({ id, question }) => [id, question]));
  assert.deepEqual(states({ answers }, mine), [undefined, ['delivered', 'pending'], ['delivered']]);
  /** A question that is a decision of its own keeps its id. */
  const alone = given('a', 15, { ...lost, receipt: receipt('unreachable') });
  const [{ answer: one }, ...rest] = weave({ turns: [], more: false, answers: [answer('a', 15)] }, [alone]);
  assert.deepEqual([one.question, one.recipients[0].state, rest], ['Virgule ou point-virgule ?', 'unreachable', []]);
});

test('what became of the answers given together is told once, after the last one', () => {
  const mine = [given('a', 15, linked), given('b', 15, linked), given('c', 15, { ...linked, receipt: receipt('pending') })];
  const page = { turns: [], more: false };
  assert.deepEqual(weave(page, mine).map((x) => x.answer.recipients), [null, null, mine[2].receipt.recipients]);
});

test('without a receipt, what became of an answer is what the daemon says of it', () => {
  const answers = [
    answer('a', 15, { ...linked, thread: 't2', asker: null, state: 'pending' }),
    answer('b', 15, linked),
    answer('c', 15, linked),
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
  const mine = [given('b', 15, { ...linked, receipt: receipt('delivered', 'delivered') })];
  assert.deepEqual(told(answers.slice(0, 1), mine).at(-1), mine[0].receipt.recipients, 'the receipt of this window goes first');
});

test('answers given together keep the order of their decision, told by this window, by the daemon or by both', () => {
  const order = ['c', 'a', 'b'];
  const answers = order.map((id) => answer(id, 15, linked));
  const mine = order.map((id) => given(id, 15, { ...linked, receipt: id === 'b' ? receipt('delivered') : null }));
  for (const [page, own] of [[{}, mine], [{ answers }, mine], [{ answers }, []]])
    assert.deepEqual(shown({ turns: [], ...page }, own), order);
  const told = weave({ turns: [], more: false }, mine).map((x) => x.answer.recipients);
  assert.deepEqual(told, [null, null, mine[2].receipt.recipients], 'what became of them comes last');
});

test('two decisions can have one time: each one tells what became of its own answers', () => {
  const each = [undefined, ['delivered'], ['pending']];
  const mine = [
    given('a', 15, linked),
    given('b', 15, { ...linked, receipt: receipt('delivered') }),
    given('c', 15, { receipt: receipt('pending') }),
  ];
  assert.deepEqual(states({}, mine), each, 'this window');
  const answers = [answer('a', 15, linked), answer('b', 15, linked), answer('c', 15, { state: 'pending' })];
  assert.deepEqual(states({ answers }, []), each, 'the daemon');
  const again = [given('linked', 15, { ...lost, receipt: receipt('delivered') })];
  assert.deepEqual(shown({ turns: [], answers: answers.slice(2) }, again), ['linked', 'c'], 'only its own copies take its place');
  assert.deepEqual(lastSent(answers.slice(0, 2)), answers.slice(0, 2));
  assert.deepEqual(lastSent(answers), answers.slice(2), 'the last one is the one that was sent alone');
  assert.deepEqual(lastSent([]), []);
});

test('at one time, the last decision is the one that the daemon tells last, or the one it does not have yet', () => {
  const [a, b, c] = ['a', 'b', 'c'].map((id) => answer(id, 15));
  const mine = [given('a', 15)];
  assert.deepEqual(latest([a, b], mine), [b], 'a terminal answered after this window');
  assert.deepEqual(latest([b, a], mine), mine, 'this window answered last, in its own words');
  assert.deepEqual(latest([b, c], mine), mine, 'the daemon has not told it yet');
  assert.deepEqual(latest([answer('b', 16)], mine), [answer('b', 16)]);
  assert.deepEqual(latest([answer('b', 14)], mine), mine);
  assert.deepEqual(latest([a, b], []), [b]);
  assert.deepEqual(latest([], mine), mine);
});

test('an answer of the very time of a clear is new when it did not show', () => {
  const answers = [answer('a', 15), answer('b', 15, linked), answer('c', 15, linked), answer('d', 15)];
  const cleared = { seq: 0, at: minute(15), decisions: ['a', 'linked'] };
  assert.deepEqual(shown({ turns: [], answers }, [], undefined, cleared), ['d']);
  assert.deepEqual(shown({ turns: [] }, [given('a', 15), given('d', 15)], undefined, cleared), ['d']);
  assert.deepEqual(shown({ turns: [], answers }, [], undefined, { seq: 0, at: minute(15) }), [], 'a mark without them');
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
    { decision: '' },
    { decision: 'x'.repeat(129) },
    { decision: undefined },
    { at: 'yesterday' },
    { at: null },
    { thread: '' },
    { thread: undefined },
    { asker: 3 },
    { asker: undefined },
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
  const many = Array.from({ length: 201 }, (_, i) => answer(`a${i}`, 5));
  assert.equal(answersOf(many), undefined);
  assert.equal(answersOf(many.slice(1)).length, 200);
  assert.equal(answersOf([null]), undefined);
});

test('what was decided is one closed list and one count', () => {
  const item = answer('a', 5, { by: 'chief', why: null });
  const decided = { proposals: 4, items: [item, { ...item, id: 'b', by: 'coordinator', why: 'Un lien se partage.' }] };
  assert.equal(decidedOf(decided), decided);
  assert.ok(decidedOf({ proposals: 0, items: [] }));
  const many = Array.from({ length: 51 }, (_, i) => ({ ...item, id: `a${i}` }));
  assert.equal(decidedOf({ proposals: 0, items: many }), undefined);
  assert.equal(decidedOf({ proposals: 0, items: many.slice(1) }).items.length, 50);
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

test('what moved stays inside its interval, and is closed and bounded', () => {
  const cursor = { epoch: 'e1', seq: 40, witness: 'w40' };
  const thread = {
    thread: 't1', root: 't0', label: 'export-csv', state: 'working', resolution: null, failed: true, last: 30,
    at: '2026-12-24T09:10:00.000Z',
    pr: { number: 12, state: 'open', url: 'https://github.com/demo/api/pull/12', title: 'feat: export the invoices' },
  };
  const whole = { since: '2026-12-24T08:00:00.000Z', through: cursor, more: false, gap: false, deleted: 3, prs: 2, threads: [thread] };
  const part = { ...whole, more: true, through: { epoch: 'e1', seq: 30, witness: 'w30' } };
  assert.equal(movedOf(whole, 10, cursor), whole);
  assert.equal(movedOf(part, 10, cursor), part);
  assert.ok(movedOf({ ...whole, threads: [{ ...thread, pr: null }, { ...thread, thread: 'x'.repeat(128) }] }, 10, cursor));
  assert.ok(movedOf({ ...whole, deleted: 0, prs: 0, threads: [] }, 40, cursor));
  for (const resolution of ['merged', 'closed', 'done', 'owner', undefined])
    assert.ok(movedOf({ ...whole, threads: [{ ...thread, state: 'resolved', resolution }] }, 10, cursor), resolution);
  for (const title of [null, undefined, 'é'.repeat(256)])
    assert.ok(movedOf({ ...whole, threads: [{ ...thread, pr: { ...thread.pr, title } }] }, 10, cursor), title);
  assert.equal(movedOf(undefined, 10, cursor), undefined);
  for (const wrong of [
    null,
    { ...whole, since: 'hier soir' },
    { ...whole, more: true },
    { ...part, more: false },
    { ...whole, gap: undefined },
    { ...whole, through: undefined },
    { ...whole, through: { ...cursor, epoch: 'e2' } },
    { ...whole, through: { ...cursor, witness: 'w39' } },
    { ...part, through: { ...cursor, seq: 9 } },
    { ...part, through: { epoch: 'e1', seq: '30', witness: 'w30' } },
    { ...part, through: { epoch: 'e1', seq: 30, witness: 42 } },
    { ...part, through: { epoch: 'e1', seq: 30, witness: '' } },
    { ...whole, deleted: -1 },
    { ...whole, prs: undefined },
    { ...whole, threads: undefined },
    { ...whole, threads: [null] },
    { ...whole, threads: [thread, thread] },
    { ...whole, threads: Array.from({ length: 101 }, (_, i) => ({ ...thread, thread: `t${i}` })) },
    ...[
      { thread: 'x'.repeat(129) },
      { state: 'done' },
      { resolution: 'failed' },
      { failed: 'yes' },
      { last: 10 },
      { last: 41 },
      { at: 'hier soir' },
      { at: undefined },
      { root: null },
      { label: '' },
      { pr: undefined },
    ].map((edit) => ({ ...whole, threads: [{ ...thread, ...edit }] })),
    ...[{ state: 'OPEN' }, { title: '' }, { title: 'x'.repeat(257) }, { title: 12 }].map((edit) => ({
      ...whole,
      threads: [{ ...thread, pr: { ...thread.pr, ...edit } }],
    })),
  ])
    assert.equal(movedOf(wrong, 10, cursor), undefined, JSON.stringify(wrong));
});

test('what the Chief told goes at its time among the exchanges, and news one after the other share a message', () => {
  const lived = weave({ turns: [turn(1, 10), turn(2, 20)], more: false, answers: [answer('a', 15)] });
  const told = (at, opening) => ({ at: answer('x', at).at, paragraphs: [], ...(opening && { opening }) });
  const order = (...messages) =>
    among(lived, messages).map((item) =>
      'turn' in item ? `t${item.turn.seq}` : 'answer' in item ? item.answer.id : item.told.map(({ at }) => new Date(at).getUTCMinutes()),
    );
  assert.deepEqual(order(), ['t1', 'a', 't2']);
  assert.deepEqual(order(told(5), told(12), told(15), told(25)), [[5], 't1', [12], 'a', [15], 't2', [25]]);
  assert.deepEqual(order(told(16), told(17), told(21), told(22)), ['t1', 'a', [16, 17], 't2', [21, 22]]);
  assert.deepEqual(order(told(21, true), told(22), told(23)), ['t1', 'a', 't2', [21], [22, 23]], 'an opening stays alone');
  assert.deepEqual(order(told(21), told(22, true)), ['t1', 'a', 't2', [21], [22]]);
  assert.equal(lived.length, 3, 'the exchanges stay as they were');

  /** The board of these news was read before the last message, which already showed when they came. */
  const late = { ...told(19), nth: 1 };
  const came = new Map([[1, minute(20)]]);
  const placed = (exchanges, ...messages) =>
    among(exchanges, messages, came).map((item) => ('turn' in item ? `t${item.turn.seq}` : 'answer' in item ? item.answer.id : 'told'));
  assert.deepEqual(placed(lived, late), ['t1', 'a', 't2', 'told']);
  const next = weave({ turns: [turn(1, 10), turn(2, 20), turn(3, 21)], more: false, answers: [answer('b', 19)] });
  assert.deepEqual(placed(next, late), ['t1', 'b', 't2', 'told', 't3'], 'then it keeps its place');
});
