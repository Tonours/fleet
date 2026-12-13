import assert from 'node:assert/strict';
import { test } from 'node:test';
import { pixels, requireMatch } from './pixels.mjs';

const image = { width: 2, height: 1, data: Uint8ClampedArray.of(0, 0, 0, 255, 255, 255, 255, 255) };

test('identical images pass and a missing scene fails', () => {
  const { count, diff } = pixels(image, structuredClone(image));
  assert.equal(count, 0);
  assert.ok(diff.every((v) => v === 0));
  requireMatch(['fil'], { fil: count });
  assert.throws(() => requireMatch(['fil', 'flotte'], { fil: count }), /flotte/);
});

test('one level on one channel of the last pixel fails the gate', () => {
  const other = structuredClone(image);
  other.data[6]--;
  const { count, diff } = pixels(image, other);
  assert.equal(count, 1);
  assert.equal(diff[3], 0);
  assert.equal(diff[7], 255);
  assert.throws(() => requireMatch(['fil'], { fil: count }), /fil/);
  other.data[4]--;
  assert.equal(pixels(image, other).count, 1);
  assert.throws(() => pixels(image, { ...other, width: 1, height: 2 }), /sizes/);
});
