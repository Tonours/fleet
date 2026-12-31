import assert from 'node:assert/strict';
import { test } from 'node:test';
import { roomOf } from '../src/keyboard.ts';

/** What the window tells, one size after the other. */
const after = (...sizes) =>
  sizes.reduce((was, [width, height, writes = false]) => roomOf(was, { width, height, writes }), { width: 360, full: 780, shared: false }).shared;

test('a keyboard is open once the height leaves it its room under a field', () => {
  assert.equal(after([360, 456, true]), true);
  assert.equal(after([360, 780, true]), false);
  assert.equal(after([360, 700, true]), false, 'the bars of a browser are no keyboard');
});

test('it stays until the height comes back, whatever had the focus meanwhile', () => {
  assert.equal(after([360, 456, true], [360, 456]), true);
  assert.equal(after([360, 456, true], [360, 500]), true, 'the line of words over it left');
  assert.equal(after([360, 456, true], [360, 456], [360, 780]), false);
});

test('a window that shares its screen has no keyboard until one opens in it', () => {
  assert.equal(after([360, 390]), false);
  assert.equal(after([360, 390], [360, 200, true]), true);
  assert.equal(after([360, 390], [360, 200, true], [360, 390]), false);
});

test('a phone that turns while one writes keeps its keyboard until its height grows', () => {
  assert.equal(after([360, 456, true], [780, 160, true]), true);
  assert.equal(after([360, 456, true], [780, 160]), true);
  assert.equal(after([360, 456, true], [780, 160], [780, 360]), false);
  assert.equal(after([360, 456, true], [780, 160], [780, 360], [780, 160, true]), true);
  assert.equal(after([780, 360]), false);
});
