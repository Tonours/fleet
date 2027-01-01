import assert from 'node:assert/strict';
import { test } from 'node:test';
import { renewed } from '../src/renewed.ts';

const id = (row) => row.id;
const rows = () => [{ id: 1, text: 'a' }, { id: 2, text: 'b' }];

test('a reading that brings nothing gives the same list', () => {
  const had = rows();
  assert.equal(renewed(had, rows(), id), had);
  const none = [];
  assert.equal(renewed(none, [], id), none);
});

test('only the rows that changed are new', () => {
  const had = rows();
  const next = renewed(had, [{ id: 1, text: 'a' }, { id: 2, text: 'c' }, { id: 3, text: 'd' }], id);
  assert.notEqual(next, had);
  assert.equal(next[0], had[0]);
  assert.deepEqual(next, [{ id: 1, text: 'a' }, { id: 2, text: 'c' }, { id: 3, text: 'd' }]);
});

test('rows that leave or change places give a new list', () => {
  const had = rows();
  assert.deepEqual(renewed(had, [{ id: 2, text: 'b' }], id), [had[1]]);
  assert.deepEqual(renewed(had, rows().reverse(), id), [had[1], had[0]]);
});
