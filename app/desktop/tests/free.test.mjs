import assert from 'node:assert/strict';
import { test } from 'node:test';
import { freeOver, gap } from '../src/free.ts';

const column = { top: 100, bottom: 800, own: 60 };
const block = (top, bottom) => ({ top, bottom });

test('a card stands right over the foot of an empty column', () => {
  assert.equal(freeOver(column, []), 0);
  assert.equal(freeOver(column, [block(100, 300)]), 0);
});

test('it goes over what stands there, to the lowest place where it fits', () => {
  assert.equal(freeOver(column, [block(700, 780)]), 100 + gap);
  assert.equal(freeOver(column, [block(300, 400), block(760, 790)]), 40 + gap);
  // Between two blocks, only with its room on both sides.
  assert.equal(freeOver(column, [block(300, 676), block(760, 790)]), 40 + gap);
  assert.equal(freeOver(column, [block(300, 677), block(760, 790)]), 500 + gap);
  // Whatever their order, and even one over the other.
  assert.equal(freeOver(column, [block(760, 790), block(720, 780), block(300, 636)]), 80 + gap);
});

test('without a free place it has none', () => {
  assert.equal(freeOver(column, [block(150, 790)]), undefined);
  assert.equal(freeOver(column, [block(100 + 60 + 2 * gap, 790)]), 800 - 184 + gap);
  assert.equal(freeOver(column, [block(100 + 60 + 2 * gap - 1, 790)]), undefined);
  // What is scrolled away takes no place.
  assert.equal(freeOver(column, [block(-400, 90), block(805, 1200)]), 0);
});
