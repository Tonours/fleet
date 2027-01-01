import assert from 'node:assert/strict';
import test from 'node:test';
import {
  cancelSteps,
  leaveSteps,
  overlayDim,
  shadeOf,
  sheetCancelSteps,
  sheetDrop,
  swipeCommits,
  swipeSteps,
  transformOf,
} from '../src/leaving.ts';
import { resists } from '../src/motion.ts';

test('shade is zero at both ends so rounded corners come and go smoothly', () => {
  assert.equal(shadeOf(0), 0);
  assert.equal(shadeOf(-0.2), 0);
  assert.equal(shadeOf(1), 0);
  assert.equal(shadeOf(1.5), 0);
  assert.ok(Math.abs(shadeOf(0.1) - 0.9) < 1e-9);
  assert.ok(shadeOf(0.05) > 0 && shadeOf(0.05) < shadeOf(0.1));
  assert.ok(shadeOf(0.5) > 0 && shadeOf(0.5) < shadeOf(0.1));
  assert.ok(shadeOf(0.9) > 0 && shadeOf(0.9) < shadeOf(0.5));
});

test('leaving page scales to 90% and shifts 18 px aside with subtle vertical follow', () => {
  assert.equal(transformOf(0, 1, 0), 'translate(0px, 0px) scale(1)');
  assert.equal(transformOf(1, 1, 0), 'translate(18px, 0px) scale(0.9)');
  assert.equal(transformOf(1, -1, 0), 'translate(-18px, 0px) scale(0.9)');
  assert.equal(transformOf(0.5, 1, 100), 'translate(9px, 2px) scale(0.95)');
  assert.equal(transformOf(0.5, 1, Number.NaN), 'translate(9px, 0px) scale(0.95)');
});

test('sheets drop 72 px and overlays dim to half opacity', () => {
  assert.equal(sheetDrop(0), 0);
  assert.equal(sheetDrop(0.5), 36);
  assert.equal(sheetDrop(1), 72);
  assert.equal(overlayDim(0), 1);
  assert.equal(overlayDim(0.5), 0.75);
  assert.equal(overlayDim(1), 0.5);
});

test('cancel spring returns monotonically to 0 without bouncing in 200 to 290 ms', () => {
  const steps = cancelSteps(0.5);
  assert.equal(steps[0], 0.5);
  assert.equal(steps.at(-1), 0);
  for (let i = 1; i < steps.length; i++) assert.ok(steps[i] <= steps[i - 1], `step ${i} bounced`);
  const ms = (steps.length - 1) * 16;
  assert.ok(ms >= 200 && ms <= 290, `expected 200..290 ms, got ${ms} ms`);
});

test('leave spring glides off-screen in the direction of the edge without reversing', () => {
  const right = leaveSteps(9, 1, 360, 0.2);
  assert.equal(right[0], 9);
  assert.equal(right.at(-1), 390);
  for (let i = 1; i < right.length; i++) assert.ok(right[i] >= right[i - 1]);

  const left = leaveSteps(-9, -1, 360, 0.2);
  assert.equal(left[0], -9);
  assert.equal(left.at(-1), -390);
  for (let i = 1; i < left.length; i++) assert.ok(left[i] <= left[i - 1]);
});

test('sheet cancel spring returns monotonically from drop to 0', () => {
  const steps = sheetCancelSteps(0.5);
  assert.equal(steps[0], 36);
  assert.equal(steps.at(-1), 0);
  for (let i = 1; i < steps.length; i++) assert.ok(steps[i] <= steps[i - 1]);
});

test('bar swipe resists boundaries, commits past 40 % or on a quick throw, and springs without bouncing', () => {
  assert.equal(resists(0), 0);
  assert.equal(resists(100), 16);
  assert.equal(resists(-100), -16);
  assert.equal(resists(Number.NaN), 0);

  // Past 40 % commits unless thrown back; quick throw commits from anywhere; 38 % slow drag returns.
  assert.equal(swipeCommits(-148, 390, -0.05, 1), false);
  assert.equal(swipeCommits(-164, 390, -0.05, 1), true);
  assert.equal(swipeCommits(-164, 390, 0.25, 1), false);
  assert.equal(swipeCommits(-40, 390, -0.5, 1), true);
  assert.equal(swipeCommits(148, 390, 0.05, -1), false);
  assert.equal(swipeCommits(164, 390, 0.05, -1), true);
  assert.equal(swipeCommits(40, 390, 0.5, -1), true);
  assert.equal(swipeCommits(80, 390, 0.1, -1), false);

  const back = swipeSteps(-90, 0, 0);
  assert.equal(back[0], -90);
  assert.equal(back.at(-1), 0);
  for (let i = 1; i < back.length; i++) assert.ok(back[i] >= back[i - 1]);

  const onward = swipeSteps(-140, -390, -0.6);
  assert.equal(onward[0], -140);
  assert.equal(onward.at(-1), -390);
  for (let i = 1; i < onward.length; i++) assert.ok(onward[i] <= onward[i - 1]);
});
