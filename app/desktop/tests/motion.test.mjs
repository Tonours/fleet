import assert from 'node:assert/strict';
import { test } from 'node:test';
import { spring } from '../src/motion.ts';

const steps = (places) => places.slice(1).map((place, i) => place - places[i]);
const time = (places) => (places.length - 1) * 16;

test('What is let go comes back to its place without a bounce, however it was thrown', () => {
  for (const from of [2, 60, 250, 700])
    for (const speed of [-6, -0.4, 0, 0.4, 6]) {
      const places = spring(from, 0, speed, 0.024);
      assert.equal(places[0], from);
      assert.equal(places.at(-1), 0);
      assert.ok(places.every((place) => place >= 0), `${from} px at ${speed}`);
      // Thrown further, it still turns only once.
      const turns = steps(places).filter((step, i, all) => i && Math.sign(step) !== Math.sign(all[i - 1]));
      assert.ok(turns.length <= (speed > 0 ? 1 : 0), `${from} px at ${speed}`);
      assert.ok(time(places) >= 96 && time(places) <= 480, `${time(places)} ms`);
    }
});

test('It leaves the finger at its speed, and is within a pixel of its place when it stops', () => {
  const first = (...how) => steps(spring(...how))[0];
  // On its way out, a finger that went twice as fast is further after one frame.
  assert.ok(first(60, 524, 0, 0.03) < first(60, 524, 1, 0.03) && first(60, 524, 1, 0.03) < first(60, 524, 2, 0.03));
  // On its way back too, and the other way it still goes on a little before it turns.
  assert.ok(first(300, 0, -1.5, 0.024) < first(300, 0, 0, 0.024) && first(300, 0, 6, 0.024) > 0);
  for (const from of [20, 120, 600]) assert.ok(Math.abs(spring(from, 0, 0, 0.024).at(-2)) < 1);
  assert.ok(spring(20, 0, 0, 0.024).length < spring(600, 0, 0, 0.024).length);
});

test('Pulled over its edge, it comes back down and stops there', () => {
  for (const speed of [-3, 0, 3]) {
    const places = spring(-32, 0, speed, 0.024);
    assert.ok(places.every((place) => place <= 0), `at ${speed}`);
  }
});
