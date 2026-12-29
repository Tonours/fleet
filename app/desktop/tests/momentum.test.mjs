import assert from 'node:assert/strict';
import test from 'node:test';
import { momentum } from '../src/momentum.ts';

/** A scroll whose steps come each 16 ms, up or down, on a clock of its own. */
function scroll(t) {
  let now = 1000;
  t.mock.method(performance, 'now', () => now);
  const rolls = momentum();
  return {
    rolls,
    wait: (ms) => void (now += ms),
    step: (deltaY, moves = true) => {
      now += 16;
      rolls.wheel({ deltaY, timeStamp: now });
      if (moves) rolls.scrolled(-deltaY);
    },
    send: () => {
      rolls.sends();
      rolls.leaves();
    },
  };
}

test('a scroll that slows down goes on by itself after a message', (t) => {
  const { rolls, step, send } = scroll(t);
  step(-60);
  send();
  for (const by of [-50, -40, -30]) {
    step(by, false);
    assert.equal(rolls.carries(-by), true);
    rolls.scrolled(-by);
  }
});

test('a new scroll before the last one ends is the owner’s', (t) => {
  const { rolls, step, send } = scroll(t);
  step(-60);
  send();
  for (let by = -54; by < -6; by *= 0.9) step(by);
  assert.equal(rolls.carries(5), true);
  step(-50, false);
  assert.equal(rolls.carries(50), false);
});

test('what the wheel does sideways changes nothing', (t) => {
  const { rolls, step, send, wait } = scroll(t);
  step(-60);
  send();
  for (let i = 0; i < 14; i++) {
    wait(8);
    rolls.wheel({ deltaY: 0, timeStamp: performance.now() });
  }
  step(-50, false);
  assert.equal(rolls.carries(50), true);
});

test('a scroll that turns back is the owner’s', (t) => {
  const { rolls, step, send } = scroll(t);
  step(60);
  send();
  step(-40, false);
  assert.equal(rolls.carries(40), false);
});

test('once the wheel is quiet, the page goes only where the wheel sent it', (t) => {
  const { rolls, step, send, wait } = scroll(t);
  step(-60);
  send();
  step(-50, false);
  // An engine that smooths the wheel goes on, step after step.
  for (const _ of [1, 2]) {
    wait(100);
    assert.equal(rolls.carries(20), true);
    rolls.scrolled(20);
  }
  wait(100);
  assert.equal(rolls.carries(20), false, 'more than what is left to go');
  assert.equal(rolls.carries(10), true);
  // After a gap it is the scroll bar, however little it moves.
  wait(100);
  assert.equal(rolls.carries(10), false);
});

test('a step that comes before its event waits for it', (t) => {
  const { rolls, step, send } = scroll(t);
  step(-60);
  send();
  // A step can be longer than the last one, as its event can.
  for (const up of [40, 70]) {
    assert.equal(rolls.carries(up), true);
    assert.equal(rolls.early(up), true);
    step(-up, false);
    assert.equal(rolls.carries(up), true);
    assert.equal(rolls.early(up), false);
    rolls.scrolled(up);
  }
  assert.equal(rolls.carries(220), false, 'no step of that scroll');
});

test('the scroll bar moves the page before the wheel does', (t) => {
  const { rolls, step, send, wait } = scroll(t);
  step(-60);
  send();
  step(-60, false);
  assert.equal(rolls.carries(40), true, 'as a part of the step that the wheel asked');
  rolls.scrolled(40);
  // The step of the wheel comes on top: together they go further than it asked.
  assert.equal(rolls.early(60), true);
  wait(200);
  assert.equal(rolls.carries(60), false, 'the owner reads there');
});
