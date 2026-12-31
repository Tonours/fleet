import assert from 'node:assert/strict';
import { test } from 'node:test';
import { roomOf } from '../src/keyboard.ts';

/** What the window tells, one size after the other. Another width is that of a phone that turned, unless it says not. */
const after = (...sizes) =>
  sizes.reduce(
    (was, [width, height, writes = false, turned = width !== was.width]) => roomOf(was, { width, height, writes, turned }),
    { width: 360, full: 780, shared: false },
  ).shared;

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

test('a phone that turns as its keyboard leaves has the height that was its width', () => {
  assert.equal(after([360, 456, true], [780, 360, true]), false);
  assert.equal(after([360, 456, true], [780, 340, true]), false, 'the system has more of its bars there');
  assert.equal(after([360, 456, true], [780, 360, true], [780, 160, true]), true, 'it comes back once the phone has turned');
  assert.equal(after([360, 456, true], [780, 360, true], [780, 160, true], [780, 360, true]), false);
  assert.equal(after([780, 360], [780, 160, true], [360, 456, true]), true);
  assert.equal(after([780, 360], [780, 160, true], [360, 780, true]), false);
});

test('a phone that turns as its keyboard comes has it', () => {
  assert.equal(after([780, 160, true]), true);
  assert.equal(after([780, 160, true], [780, 160]), true);
  assert.equal(after([780, 160, true], [780, 360]), false);
  assert.equal(after([780, 360], [360, 456, true]), true);
  assert.equal(after([780, 160]), false, 'nobody writes in it');
});

test('a window that gives a part of its width to another one keeps its height', () => {
  const tablet = [1280, 800];
  assert.equal(after(tablet, [640, 800, true, false]), false, 'one writes in it without the keyboard of the screen');
  assert.equal(after(tablet, [640, 450, true, false]), true, 'it comes at the same time');
  assert.equal(after(tablet, [1280, 450, true], [640, 450, true, false]), true);
  assert.equal(after(tablet, [1280, 450, true], [640, 800, true, false]), false, 'it leaves at the same time');
  assert.equal(after(tablet, [1280, 450, true], [640, 450, true, false], [640, 800]), false);
  assert.equal(after(tablet, [640, 450, true, false], [640, 580, true]), true, 'a lower keyboard is still one');
});

test('a tablet that turned before it shares its width still knows its height', () => {
  const shares = [[800, 1280], [1280, 450, true], [640, 450, true, false]];
  assert.equal(after(...shares, [640, 580]), true, 'a lower keyboard is still one');
  assert.equal(after(...shares, [640, 780]), false);
});
