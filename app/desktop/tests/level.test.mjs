import assert from 'node:assert/strict';
import { test } from 'node:test';
import { levels } from '../src/level.ts';

const gap = 12;
/** What is said of the lines that start there: 20 px each. */
const said = (...all) => all.map(([line, height]) => ({ at: line - 10, end: line + 20, height }));
/** Where each one shows while the window goes down to `bottom`: as the browser places what sticks over the foot. */
const shown = (places, all, foot, bottom) =>
  places.map(({ from, room, raise }, i) => Math.min(from + room - all[i].height, Math.max(from, bottom - foot - raise - all[i].height)));

test('what is said of a line stands level with it, and under what is said of the one before', () => {
  const all = said([500, 58], [900, 58], [920, 58], [940, 78]);
  const tops = levels(all, 200, 212, gap).map(({ from, room }, i) => from + room - all[i].height);
  assert.deepEqual(tops, [490, 890, 960, 1030]);
});

test('it never covers what stands at the top of the margin', () => {
  const all = said([100, 58], [120, 58], [900, 58]);
  const tops = levels(all, 300, 212, gap).map(({ from, room }, i) => from + room - all[i].height);
  assert.deepEqual(tops, [300, 370, 890]);
});

test('however far the page goes, each one shows over the foot with its line, and none covers another', () => {
  const foot = 212;
  for (const all of [
    said([500, 58]),
    said([500, 58], [520, 218], [540, 58], [700, 98]),
    said([240, 58], [600, 58], [940, 58], [1280, 58], [1300, 218]),
    said([210, 158], [230, 58], [250, 58], [1600, 58]),
  ]) {
    const over = 200;
    const places = levels(all, over, foot, gap);
    for (let bottom = 400; bottom < 2200; bottom += 7) {
      const tops = shown(places, all, foot, bottom);
      tops.forEach((top, i) => {
        assert.ok(top >= over, 'under what stands at the top');
        if (i) assert.ok(top >= tops[i - 1] + all[i - 1].height + gap, `none covers another, ${bottom}`);
      });
      const down = all.findLastIndex(({ end }) => end <= bottom);
      if (down < 0) continue;
      /** With room for them all between the top of the margin and the foot. */
      const need = all.slice(0, down + 1).reduce((sum, { height }) => sum + height + gap, 0);
      if (bottom - foot - over >= need) assert.ok(tops[down] + all[down].height <= bottom - foot, `the last one that has its line on screen shows whole, ${bottom}`);
    }
  }
});

test('at the end of the page each one still stands in the margin', () => {
  const all = said([900, 58], [1000, 58], [1050, 58]);
  const tops = levels(all, 200, 212, gap, 1000).map(({ from, room }, i) => from + room - all[i].height);
  assert.deepEqual(tops, [802, 872, 942]);
  assert.deepEqual(levels(all, 900, 212, gap, 1000).map(({ from }) => from), [900, 970, 1040], 'the words that stand at its top come first');
});

test('nothing is said of any line', () => assert.deepEqual(levels([], 200, 212, gap), []));
