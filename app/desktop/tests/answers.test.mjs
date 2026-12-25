import assert from 'node:assert/strict';
import { test } from 'node:test';
import { weave } from '../src/answers.ts';

const minute = (n) => Date.UTC(2026, 11, 24, 8, n);
const turn = (seq, sent) => ({ seq, operation: `op-${seq}`, sent: minute(sent) });
const answer = (id, at) => ({ id, at: new Date(minute(at)).toISOString() });
/** What a page shows, as `t<seq>` for a turn and its id for an answer. */
const shown = (page, mine, until, cleared) =>
  weave({ more: false, ...page }, mine, until, cleared).map((x) => ('turn' in x ? `t${x.turn.seq}` : x.answer.id));

test('an answer takes its place between two turns, by its time', () => {
  const turns = [turn(1, 10), turn(2, 20), turn(3, 30)];
  const answers = [answer('a', 15), answer('b', 16), answer('c', 40)];
  assert.deepEqual(shown({ turns }, answers), ['t1', 'a', 'b', 't2', 't3', 'c']);
  assert.deepEqual(shown({ turns }, answers.toReversed()), ['t1', 'a', 'b', 't2', 't3', 'c'], 'in any order');
  assert.deepEqual(shown({ turns }, [answer('a', 20)]), ['t1', 't2', 'a', 't3'], 'at the same instant');
});

test('an answer given before the first turn, or without any turn, still shows', () => {
  assert.deepEqual(shown({ turns: [turn(1, 10)] }, [answer('a', 5)]), ['a', 't1']);
  assert.deepEqual(shown({ turns: [] }, [answer('a', 5)]), ['a']);
  assert.deepEqual(shown({ turns: [] }), []);
  assert.deepEqual(shown({ turns: [], more: true }, [answer('a', 5)]), ['a']);
});

test('an answer of this session shows on one page only', () => {
  const mine = [answer('old', 5), answer('edge', 30), answer('new', 35)];
  const newest = { turns: [turn(3, 30), turn(4, 40)], more: true };
  const older = { turns: [turn(1, 10), turn(2, 20)], more: false };
  assert.deepEqual(shown(newest, mine), ['t3', 'edge', 'new', 't4']);
  assert.deepEqual(shown(older, mine, minute(30)), ['old', 't1', 't2']);
});

test('an answer given after a clear stays when a message follows it', () => {
  const page = { turns: [turn(8, 10), turn(9, 20), turn(10, 40)], more: true };
  const mine = [answer('old', 5), answer('a', 30)];
  assert.deepEqual(shown(page, mine), ['t8', 't9', 'a', 't10']);
  assert.deepEqual(shown(page, mine, undefined, 9), ['a', 't10']);
  assert.deepEqual(shown({ turns: page.turns.slice(0, 2), more: true }, mine, undefined, 9), ['a']);
});
