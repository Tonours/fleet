import assert from 'node:assert/strict';
import { test } from 'node:test';
import { walk } from '../src/walk.ts';

const name = (column, subject, more) => ({ column, subject, ...more });
/** The conversation names two subjects and a number. The third column has one row for each that moved. */
const wide = {
  columns: 3,
  column: 0,
  names: [
    name(0, 'portail'),
    name(0, 'export'),
    name(0),
    name(2, 'facture', { row: true }),
    name(2, 'export', { row: true }),
    name(2, 'photo', { row: true }),
  ],
  focus: -1,
  subject: 'portail',
  every: ['portail', 'facture', 'export', 'photo', 'tarifs'],
};
/** The names that a key gives one after the other, each with what shows beside. */
function press(place, key, times) {
  const seen = [];
  for (let n = 0; n < times; n++) {
    const move = walk(key, place);
    if (!move) return [...seen, null];
    seen.push([move.name, move.beside]);
    place = { ...place, column: place.names[move.name].column, focus: move.name, subject: move.beside ?? place.subject };
  }
  return seen;
}

test('J and K go through the names of the conversation, then those of the third column', () => {
  assert.deepEqual(press(wide, 'j', 9), [
    [0, 'portail'],
    [1, 'export'],
    [2, undefined],
    [3, 'facture'],
    [4, 'export'],
    [5, 'photo'],
    null,
  ]);
  assert.deepEqual(press({ ...wide, column: 2, focus: 5 }, 'k', 9), [
    [4, 'export'],
    [3, 'facture'],
    [2, undefined],
    [1, 'export'],
    [0, 'portail'],
    null,
  ]);
  assert.equal(walk('k', wide), null);
  assert.equal(walk('x', wide), null);
});

test('from the second column they go on from the subject it shows, where it was opened', () => {
  const beside = { ...wide, column: 1, subject: 'export' };
  assert.deepEqual(walk('j', { ...beside, from: 0 }), { name: 2 });
  assert.deepEqual(walk('j', { ...beside, from: 2 }), { name: 5, beside: 'photo' });
  assert.deepEqual(walk('k', { ...beside, from: 2 }), { name: 3, beside: 'facture' });
  assert.deepEqual(walk('j', beside), { name: 2 });
});

test('from a subject that no name tells, J goes to the first name', () => {
  assert.deepEqual(walk('j', { ...wide, column: 1, subject: 'tarifs' }), { name: 0, beside: 'portail' });
});

test('the title of the third column stands before its first name', () => {
  const title = { ...wide, column: 2 };
  assert.deepEqual(walk('j', title), { name: 3, beside: 'facture' });
  assert.deepEqual(walk('k', title), { name: 2 });
  assert.equal(walk('j', { ...title, names: wide.names.slice(0, 3) }), null);
});

test('with two columns, a list beside is walked alone and does not replace itself', () => {
  const names = [name(0, 'portail'), name(0, 'export'), name(1, 'facture', { row: true }), name(1, 'photo', { row: true })];
  const list = { columns: 2, column: 1, names, focus: -1, subject: null, every: wide.every };
  assert.deepEqual(press(list, 'j', 9), [[2, undefined], [3, undefined], null]);
  assert.deepEqual(press({ ...list, column: 0 }, 'j', 9), [[0, 'portail'], [1, 'export'], null]);
});

test('on one page they go through its names, and nothing shows beside', () => {
  const page = { columns: 1, column: 0, names: [name(0, 'portail'), name(0, 'export')], focus: -1, subject: null, every: wide.every };
  assert.deepEqual(press(page, 'j', 9), [[0, undefined], [1, undefined], null]);
  assert.equal(walk('j', { ...page, names: [], subject: 'export' }), null);
});

test('↑ and ↓ change the subject inside an agent, in the order of « Tous les sujets »', () => {
  const beside = { ...wide, column: 1, subject: 'facture' };
  const page = { ...beside, columns: 1, column: 0, names: [] };
  for (const place of [beside, page]) {
    assert.deepEqual(walk('ArrowDown', place), { subject: 'export' });
    assert.deepEqual(walk('ArrowUp', place), { subject: 'portail' });
    assert.equal(walk('ArrowUp', { ...place, subject: 'portail' }), null);
    assert.equal(walk('ArrowDown', { ...place, subject: 'tarifs' }), null);
  }
});

test('an agent that left the reading has no neighbour', () => {
  for (const key of ['ArrowDown', 'ArrowUp']) assert.equal(walk(key, { ...wide, column: 1, subject: 'gone' }), null);
});

test('elsewhere ↑ and ↓ scroll, except on a row of a list', () => {
  assert.equal(walk('ArrowDown', wide), null);
  assert.equal(walk('ArrowDown', { ...wide, focus: 0 }), null);
  assert.equal(walk('ArrowDown', { ...wide, column: 2 }), null);
  assert.equal(walk('ArrowDown', { ...wide, columns: 1, subject: null }), null);
  assert.deepEqual(walk('ArrowDown', { ...wide, column: 2, focus: 3 }), { name: 4, beside: 'export' });
  assert.deepEqual(walk('ArrowUp', { ...wide, column: 2, focus: 4 }), { name: 3, beside: 'facture' });
});

test('← and → change the column, stop at the ends and close nothing', () => {
  assert.deepEqual(walk('ArrowRight', wide), { column: 1 });
  assert.deepEqual(walk('ArrowRight', { ...wide, column: 1 }), { column: 2 });
  assert.equal(walk('ArrowRight', { ...wide, column: 2, focus: 4 }), null);
  assert.equal(walk('ArrowRight', { ...wide, columns: 2, column: 1 }), null);
  assert.deepEqual(walk('ArrowLeft', { ...wide, column: 2, focus: 4 }), { column: 1 });
  assert.equal(walk('ArrowLeft', wide), null);
  for (const key of ['ArrowLeft', 'ArrowRight']) assert.equal(walk(key, { ...wide, columns: 1, focus: 0 }), null);
});

test('→ on a name of the conversation goes in its subject, and ← comes back to it', () => {
  assert.deepEqual(walk('ArrowRight', { ...wide, focus: 1 }), { enter: 'export' });
  assert.deepEqual(walk('ArrowRight', { ...wide, focus: 2 }), { column: 1 }, 'what has no subject is not pressed');
  assert.deepEqual(walk('ArrowLeft', { ...wide, column: 1, subject: 'export' }), { name: 1 });
  assert.deepEqual(walk('ArrowLeft', { ...wide, column: 1, subject: 'photo' }), { column: 0 });
  assert.deepEqual(walk('ArrowLeft', { ...wide, column: 1, subject: null }), { column: 0 });
  const repeated = {
    ...wide,
    names: [name(0, 'export'), name(0, 'portail'), name(0, 'export'), name(2, 'photo', { row: true })],
    column: 1,
    subject: 'export',
    from: 0,
    opener: 2,
  };
  assert.deepEqual(walk('ArrowLeft', repeated), { name: 2 }, 'returns to the repeated link that opened it');
  assert.deepEqual(walk('j', repeated), { name: 3, beside: 'photo' }, 'J resumes from that repeated link');
});

test('a draft keeps every key, an empty field keeps the letters only', () => {
  const field = { ...wide, column: 1, subject: 'facture' };
  for (const key of ['j', 'k', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'])
    for (const draft of ['On garde', ' ']) assert.equal(walk(key, { ...field, draft }), null, key);
  for (const key of ['j', 'k']) assert.equal(walk(key, { ...field, draft: '' }), null);
  assert.deepEqual(walk('ArrowDown', { ...field, draft: '' }), { subject: 'export' });
  assert.deepEqual(walk('ArrowLeft', { ...field, draft: '' }), { column: 0 });
  assert.deepEqual(walk('ArrowRight', { ...wide, draft: '' }), { column: 1 });
  assert.equal(walk('ArrowDown', { ...wide, draft: '' }), null);
});
