import assert from 'node:assert/strict';
import test from 'node:test';
import { hand } from '../src/hand.ts';

class Element extends EventTarget {
  constructor(tag = 'p') {
    super();
    this.tag = tag;
  }
  closest(fields) {
    return fields.split(', ').includes(this.tag) ? this : null;
  }
}
class KeyboardEvent extends Event {
  constructor(key) {
    super('keydown');
    this.key = key;
  }
}

/** An owner on a clock of their own, whose wheel makes a step each 16 ms. A busy window gets it `late`. */
function owner(t) {
  let now = 1000;
  const page = new EventTarget();
  const box = new Element();
  t.mock.method(performance, 'now', () => now);
  Object.assign(globalThis, {
    Element,
    KeyboardEvent,
    addEventListener: page.addEventListener.bind(page),
    removeEventListener: page.removeEventListener.bind(page),
  });
  const one = hand();
  const free = one.attach(box);
  const act = (event, target) => {
    Object.defineProperty(event, 'target', { value: target });
    page.dispatchEvent(event);
  };
  const step = (deltaY, late = 0) => {
    now += 16;
    const event = Object.assign(new Event('wheel'), { deltaY });
    Object.defineProperty(event, 'timeStamp', { value: now - late });
    box.dispatchEvent(event);
  };
  return {
    one,
    free,
    wait: (ms) => void (now += ms),
    step,
    /** A step up, and the page goes there a moment later. */
    turn: (up, late) => (step(-up, late), (now += 2), one.went(up)),
    key: (key, tag) => act(new KeyboardEvent(key), new Element(tag)),
    press: (tag) => act(new Event('pointerdown'), new Element(tag)),
  };
}

for (const [where, late] of [['', 0], [' that a busy window gets first', 400]])
  test(`a scroll that slows down goes on by itself after a message${where}`, (t) => {
    const { one, step, wait } = owner(t);
    step(-60);
    assert.equal(one.rests, false, 'nothing was sent');
    wait(late);
    one.sends();
    for (let by = -54; by < -1; by *= 0.9) step(by, late);
    assert.deepEqual([one.rests, one.holds], [true, false], 'the message has not left');
    one.leaves();
    assert.equal(one.holds, true);
  });

test('it stops at last, and with the next message only that one counts', (t) => {
  const { one, step, wait } = owner(t);
  step(-60);
  one.sends();
  one.leaves();
  wait(2999);
  assert.equal(one.holds, true);
  wait(1);
  assert.deepEqual([one.rests, one.holds], [false, false]);
  step(-60);
  one.sends();
  assert.deepEqual([one.rests, one.holds], [true, false]);
});

test('without a scroll that goes on, all that moves the page after a message is theirs', (t) => {
  const { one, step, wait } = owner(t);
  one.sends();
  one.leaves();
  assert.deepEqual([one.rests, one.holds], [false, false]);
  step(-60);
  wait(1000);
  one.sends();
  one.leaves();
  assert.deepEqual([one.rests, one.holds], [false, false]);
});

for (const [what, does] of [
  ['a wheel that starts again', ({ step }) => step(-50)],
  ['a wheel that turns back', ({ step }) => step(6)],
  ['a wheel after a pause', ({ step, wait }) => (wait(150), step(-5))],
  ['a press, as on the scroll bar', ({ press }) => press('main')],
  ['a key that scrolls', ({ key }) => key('ArrowUp', 'main')],
  ['a key that scrolls from a field too', ({ key }) => key('PageUp', 'textarea')],
])
  test(`the owner scrolls: ${what}`, (t) => {
    const act = owner(t);
    act.step(-60);
    act.one.sends();
    act.one.leaves();
    for (let by = -54; by < -6; by *= 0.9) act.step(by);
    assert.equal(act.one.holds, true);
    does(act);
    assert.deepEqual([act.one.rests, act.one.holds], [false, false]);
  });

for (const [what, does] of [
  ['a wheel sideways', ({ step }) => { for (let i = 0; i < 8; i++) step(0); step(-5); }],
  ['a step that a busy window gets late', ({ step, wait }) => (wait(400), step(-5, 400))],
  ['what is written in a field', ({ key, press }) => { press('textarea'); key('a', 'textarea'); key('ArrowUp', 'textarea'); }],
])
  test(`the owner does not scroll: ${what}`, (t) => {
    const act = owner(t);
    act.step(-60);
    act.one.sends();
    act.one.leaves();
    for (let by = -54; by < -6; by *= 0.9) act.step(by);
    does(act);
    assert.equal(act.one.holds, true);
  });

for (const [what, goes, does] of [
  ['two slow notches of a mouse', true, ({ turn, wait }) => (turn(4), wait(450), turn(4))],
  ['one of them', false, ({ turn }) => turn(4)],
  ['two that are not one move', false, ({ turn, wait }) => (turn(4), wait(500), turn(4))],
  ['a page that Safari moves before it tells of the wheel', true, ({ step, one }) => (one.went(4), step(-4), one.went(4), step(-4))],
  ['a wheel that wavers', false, ({ turn, step }) => (turn(4), step(4), turn(4))],
  ['a trackpad', true, ({ turn }) => { for (let i = 0; i < 4; i++) turn(2); }],
  ['a wheel over a box that scrolls in the page', false, ({ step }) => step(-60)],
  ['the same, long after they did', false, ({ turn, wait, step }) => (turn(60), wait(500), step(-60))],
  ['a wheel that turned back down', false, ({ turn, step }) => (turn(60), step(4))],
  ['a page that moves once they go down', false, ({ step, one }) => (step(-4), step(60), one.went(60))],
  ['a wheel left alone since', false, ({ turn, wait }) => (turn(60), wait(500))],
  ['a press since', false, ({ turn, press }) => (turn(60), press('button'))],
  ['a press, then one notch', false, ({ one, press, turn }) => (one.went(4), press('button'), turn(4))],
  ['a key', true, ({ key, one }) => (key('ArrowUp', 'main'), one.went(40))],
  ['a key, at the first step of the page', true, ({ key, one }) => (key('PageUp', 'main'), one.went(1))],
  ['a key from a field', true, ({ key, one }) => (key('PageUp', 'textarea'), one.went(9))],
  ['a wheel that turns back by one notch, after a key that led up another box', false, ({ key, wait, turn }) => (key('ArrowUp', 'main'), wait(150), turn(4))],
  ['a key that stays in it', false, ({ key }) => key('Home', 'textarea')],
  ['a key that leads down', false, ({ turn, key }) => (turn(60), key('End', 'textarea'))],
  ['a page that moves by itself', false, ({ one }) => one.went(60)],
])
  test(`the owner ${goes ? 'goes' : 'does not go'} up: ${what}`, (t) => {
    const act = owner(t);
    does(act);
    assert.equal(act.one.climbs, goes);
  });

for (const [what, starts, does] of [
  ['once it is pressed', true, () => {}],
  ['until the page goes', false, ({ one }) => one.went(1)],
  ['for a moment only', false, ({ wait }) => wait(150)],
  ['though a wheel turns, that the page moved before the key', true, ({ step }) => step(-4)],
  ['until another one leads down', false, ({ key }) => key('End', 'main')],
])
  test(`a key that leads up is waited for ${what}`, (t) => {
    const act = owner(t);
    act.one.went(4);
    assert.equal(act.one.starts, false);
    act.key('PageUp', 'textarea');
    does(act);
    assert.equal(act.one.starts, starts);
  });

test('a wheel moves the page at once', (t) => {
  const { one, step } = owner(t);
  step(-60);
  assert.equal(one.starts, false);
});

for (const [what, goes, does] of [
  ['goes on by itself', false, ({ turn }) => turn(54)],
  ['goes on, once they pressed something else', false, ({ press, turn }) => (press('button'), turn(54))],
  ['goes on in a window that was busy', false, ({ turn, wait }) => (wait(600), turn(54, 600))],
  ['stops, and they start again', true, ({ turn, wait }) => (wait(500), turn(60))],
  ['stops, and they start again slowly, a moment later', true, ({ turn, wait }) => (wait(200), turn(4), wait(200), turn(4))],
  ['stops, and they do on a page that Safari moves before it tells of the wheel', true, ({ one, step, wait }) => (wait(200), one.went(4), step(-4), wait(200), one.went(4))],
  ['stops, and they do on one that is busy before it tells of the wheel', true, ({ one, step, wait }) => (wait(200), one.went(4), wait(200), step(-4, 220), wait(200), one.went(4))],
  ['stops, and that wheel turns by one notch', false, ({ one, step, wait }) => (wait(200), one.went(4), step(-4))],
  ['goes on, then stops, and their next wheel turns by one notch', false, ({ turn, wait }) => (turn(54), wait(200), turn(4))],
])
  test(`what they send ends their way up, and that scroll ${what}`, (t) => {
    const act = owner(t);
    act.turn(60);
    act.one.sends();
    assert.equal(act.one.climbs, false);
    does(act);
    assert.equal(act.one.climbs, goes);
  });

test('a move from before what they send says nothing of their next wheel', (t) => {
  const { one, turn } = owner(t);
  one.went(4);
  one.sends();
  turn(4);
  assert.equal(one.climbs, false);
});

test('a page that is gone hears nothing more', (t) => {
  const { one, free, press, step } = owner(t);
  step(-60);
  one.sends();
  free();
  press('main');
  step(60);
  assert.equal(one.rests, true);
});
