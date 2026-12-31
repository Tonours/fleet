import assert from 'node:assert/strict';
import { test } from 'node:test';
import { pushed, reached } from '../src/softKeyboard.ts';

const way = { from: 844, to: 544, time: 285, since: 0, curve: [0, 0.1, 0.7, 0.9, 1] };

test('the keyboard is where its curve says, from before it starts until after it stands', () => {
  assert.equal(reached(way, -8), 844);
  assert.equal(reached(way, 0), 844);
  assert.equal(reached(way, 285 / 4), 814);
  assert.equal(reached(way, (285 * 3) / 8), 844 - 0.4 * 300, 'half way between two of its points');
  assert.equal(reached(way, 285), 544);
  assert.equal(reached(way, 400), 544);
  assert.equal(reached({ ...way, time: 0 }, -1), 544);
  assert.equal(reached({ ...way, time: 0 }, 0), 544, 'a keyboard that a finger holds is there at once');
});

test('a field starts when the keyboard reaches it, and from there on they go as one', () => {
  const field = { floor: 763 };
  assert.deepEqual([844, 764, 763, 700, 544].map((top) => pushed(field, top)), [0, 0, 0, 63, 219]);
  assert.equal(pushed(undefined, 544), 0);
});
