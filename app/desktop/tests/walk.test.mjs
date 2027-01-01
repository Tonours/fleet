import assert from 'node:assert/strict';
import { test } from 'node:test';
import { walk } from '../src/walk.ts';

const name = (subject, more) => ({ subject, ...more });
const every = ['portail', 'facture', 'export', 'photo', 'tarifs'];

function press(place, key, times) {
  const seen = [];
  for (let n = 0; n < times; n++) {
    const move = walk(key, place);
    if (!move) return [...seen, null];
    seen.push(move.name);
    place = { ...place, focus: move.name };
  }
  return seen;
}

test('J and K go through the names of the active pane', () => {
  const page = { names: [name('portail'), name('export'), name()], focus: -1, subject: null, every };
  assert.deepEqual(press(page, 'j', 5), [0, 1, 2, null]);
  assert.deepEqual(press({ ...page, focus: 2 }, 'k', 5), [1, 0, null]);
  assert.equal(walk('x', page), null);
  assert.equal(walk('j', { ...page, names: [], subject: 'export' }), null);
});

test('↑ and ↓ change the subject inside an agent, in the order of « Tous les sujets »', () => {
  const page = { names: [], focus: -1, subject: 'facture', every };
  assert.deepEqual(walk('ArrowDown', page), { subject: 'export' });
  assert.deepEqual(walk('ArrowUp', page), { subject: 'portail' });
  assert.equal(walk('ArrowUp', { ...page, subject: 'portail' }), null);
  assert.equal(walk('ArrowDown', { ...page, subject: 'tarifs' }), null);
});

test('an agent that left the reading has no neighbour', () => {
  const page = { names: [], focus: -1, subject: 'gone', every };
  for (const key of ['ArrowDown', 'ArrowUp']) assert.equal(walk(key, page), null);
});

test('elsewhere ↑ and ↓ scroll, except on a row of a list', () => {
  const list = {
    names: [name('facture', { row: true }), name('export', { row: true }), name('photo', { row: true })],
    focus: -1,
    subject: null,
    every,
  };
  assert.equal(walk('ArrowDown', list), null);
  assert.equal(walk('ArrowDown', { names: [name('portail')], focus: 0, subject: null, every }), null);
  assert.deepEqual(walk('ArrowDown', { ...list, focus: 0 }), { name: 1 });
  assert.deepEqual(walk('ArrowUp', { ...list, focus: 1 }), { name: 0 });
});

test('← and → never walk columns', () => {
  const page = { names: [name('portail'), name('export')], focus: 0, subject: 'facture', every };
  for (const key of ['ArrowLeft', 'ArrowRight']) assert.equal(walk(key, page), null);
});

test('a draft keeps every key, an empty field keeps the letters only', () => {
  const field = { names: [], focus: -1, subject: 'facture', every };
  for (const key of ['j', 'k', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'])
    for (const draft of ['On garde', ' ']) assert.equal(walk(key, { ...field, draft }), null, key);
  for (const key of ['j', 'k']) assert.equal(walk(key, { ...field, draft: '' }), null);
  assert.deepEqual(walk('ArrowDown', { ...field, draft: '' }), { subject: 'export' });
  assert.equal(walk('ArrowDown', { ...field, subject: null, draft: '' }), null);
});
