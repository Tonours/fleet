import assert from 'node:assert/strict';
import { test } from 'node:test';
import { threadOf } from '../src/thread.ts';

const minute = 60_000;
const said = (key, at, kind = 'said', more) => ({ key, time: at * minute, kind, body: key, ...more });
const fact = (kind, at, more) => ({ kind, by: 'daemon', at: at === null ? null : at * minute, ...more });
const ended = (at, axis, round, more) => fact('review_end', at, { axis, round, status: 'complete', blocking: 0, ...more });
const work = (facts, { versions = facts.filter(({ kind }) => kind === 'submit').length, earlier = 0 } = {}) => ({ facts, earlier, tally: { versions } });
/** A thread in a few words, one for each line. */
const drawn = (lines) =>
  lines.map((line) => ('said' in line ? line.key : 'version' in line ? `v${line.version}` : 'note' in line ? line.note : [line.fact.kind, line.fact.phase ?? line.fact.axis, line.fact.round].filter(Boolean).join(' ')));
const talk = (entries, more) => ({ entries, ...more });

test('What was said and what happened stand in one thread, by the hour', () => {
  const lines = threadOf(
    talk([said('mission', 1, 'brief'), said('begins', 3), said('mine', 6, 'mine'), said('reply', 9, 'reply')]),
    work([fact('phase', 1, { phase: 'admitted' }), fact('plan', 4), fact('submit', 8), fact('pull', 12, { phase: 'ready' })]),
  );
  assert.deepEqual(drawn(lines), ['phase admitted', 'mission', 'begins', 'plan', 'mine', 'v1', 'reply', 'pull ready']);
  assert.deepEqual(drawn(threadOf(talk([]), work([fact('plan', 4)]))), ['plan'], 'no agent any more');
  assert.deepEqual(drawn(threadOf(talk([said('begins', 3)]))), ['begins'], 'its page is not read yet');
});

test('A fact comes before the words of its own minute, and a message on its way stays the last', () => {
  const lines = threadOf(
    talk([said('sums up', 8), said('request', Infinity, 'mine')]),
    work([fact('submit', 8), fact('pull', 20, { phase: 'checking' })]),
  );
  assert.deepEqual(drawn(lines), ['v1', 'sums up', 'pull checking', 'request']);
});

test('A fact without its hour, or that a clock set back, keeps its place in the journal', () => {
  const lines = threadOf(talk([said('a', 5), said('b', 9)]), work([fact('plan', 6), fact('wake', null), fact('retry', 2), fact('submit', 8)]));
  assert.deepEqual(drawn(lines), ['a', 'plan', 'wake', 'retry', 'v1', 'b']);
  assert.deepEqual(lines.map(({ at }) => at && at / minute), [5, 6, undefined, 2, 8, 9], 'each one says its own hour, or none');
});

test('A version has its number, though the first ones are no longer in the journal', () => {
  const facts = [fact('submit', 4, { by: 'agent' }), fact('submit', 6), fact('wake', 7)];
  assert.deepEqual(drawn(threadOf(talk([]), work(facts, { versions: 12, earlier: 300 }))), ['cut', 'v11', 'v12', 'wake']);
  assert.deepEqual(drawn(threadOf(talk([]), work([fact('submit', 4, { phase: 'checking' })]))), ['v1'], 'even when it leads to another step');
});

test('What only began is not told once its end is', () => {
  const begun = [fact('submit', 1), fact('pull', 2, { phase: 'checking' })];
  const read = [...begun, fact('pull', 3, { phase: 'reviewing' }), fact('review', 3, { axis: 'logic', round: 1 }), fact('review', 3, { axis: 'threat', round: 1 })];
  const drawnOf = (facts) => drawn(threadOf(talk([]), work(facts)));
  assert.deepEqual(drawnOf(begun), ['v1', 'pull checking']);
  assert.deepEqual(drawnOf(read), ['v1', 'pull reviewing', 'review logic 1', 'review threat 1']);
  assert.deepEqual(drawnOf([...read, ended(9, 'logic', 1)]), ['v1', 'pull reviewing', 'review threat 1', 'review_end logic 1']);
  assert.deepEqual(
    drawnOf([...read, ended(9, 'logic', 1), fact('review', 10, { axis: 'logic', round: 2 })]),
    ['v1', 'pull reviewing', 'review threat 1', 'review_end logic 1', 'review logic 2'],
    'another round is another review',
  );
  assert.deepEqual(drawnOf([...begun, fact('pull', 3, { phase: 'building' })]), ['v1', 'pull checking', 'pull building'], 'the checks that failed were awaited');
  assert.deepEqual(drawnOf([fact('pull', 3)]), [], 'a look at the PR that changed nothing');
});

test('A line keeps its name when others come, before it or after it', () => {
  const names = (lines) => lines.map(({ key }) => key);
  const facts = [fact('plan', 1), fact('submit', 2), fact('wake', 3)];
  const before = threadOf(talk([said('a', 2)]), work(facts, { earlier: 7 }));
  const after = threadOf(talk([said('a', 2)]), work([...facts.slice(1), fact('retry', 4)], { versions: 1, earlier: 8 }));
  assert.deepEqual(names(before), ['cut', 'fact7', 'fact8', 'a', 'fact9']);
  assert.deepEqual(names(after), ['cut', 'fact8', 'a', 'fact9', 'fact10']);
});

test('The way to what was said before stands where words are missing', () => {
  const entries = [said('first', 2, 'mine'), said('its reply', 4, 'reply'), said('works', 30), said('goes on', 31)];
  const facts = [fact('plan', 3), fact('submit', 29)];
  assert.deepEqual(drawn(threadOf(talk(entries, { gap: 30 * minute }), work(facts))), ['first', 'plan', 'its reply', 'v1', 'gap', 'works', 'goes on']);
  assert.deepEqual(drawn(threadOf(talk(entries, { gap: 2 * minute }), work(facts)))[0], 'gap');
  assert.deepEqual(drawn(threadOf(talk([], { gap: -Infinity }), work(facts))), ['plan', 'v1', 'gap'], 'nothing is read of it yet');
});

test('A talk that is not whole says from when it is, where that begins', () => {
  const entries = [said('mission', 1, 'brief'), said('mine', 5, 'mine'), said('works', 30)];
  const lines = threadOf(talk(entries, { lost: 30 * minute }), work([fact('plan', 3)]));
  assert.deepEqual(drawn(lines), ['mission', 'plan', 'mine', 'lost', 'works']);
  assert.equal(lines[3].at, 30 * minute);
  assert.deepEqual(threadOf(talk([], { lost: Infinity })), [{ key: 'lost', at: undefined, note: 'lost' }], 'nothing is left of it');
  assert.deepEqual(drawn(threadOf(talk(entries, { gap: 5 * minute, lost: 30 * minute }))), ['mission', 'gap', 'mine', 'lost', 'works']);
});
