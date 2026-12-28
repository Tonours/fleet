import assert from 'node:assert/strict';
import { test } from 'node:test';
import { lastSaid, parted, worked } from '../src/session.ts';

const minute = 60_000;
const entry = (key, at, kind = 'said', more) => ({ key, time: at * minute, kind, body: key, ...more });
const keys = (entries) => entries.map(({ key }) => key);

test('The last text is the last thing that the agent said at work', () => {
  const entries = [entry('brief', 0, 'brief'), entry('begin', 5), entry('end', 9), entry('step', 10, 'step'), entry('reply', 12, 'reply')];
  assert.equal(lastSaid(entries).key, 'end');
  assert.equal(lastSaid([entry('b', 5), entry('a', 2)]).key, 'b');
  assert.equal(lastSaid([entry('step', 1, 'step')]), undefined);
});

test('What came before the text folds, and what came with it or since does not', () => {
  const entries = [entry('brief', 0, 'brief'), entry('begin', 5), entry('step', 7, 'step'), entry('end', 9), entry('mine', 11, 'mine')];
  const { past, since } = parted(entries, 9 * minute);
  assert.deepEqual([keys(past), keys(since)], [['brief', 'begin', 'step'], ['end', 'mine']]);
  assert.deepEqual(keys(parted(entries, Infinity).since), []);
});

test('A message on its way is never folded, nor one that is answered after the text', () => {
  const entries = [
    entry('answered', 2, 'mine', { until: 3 * minute }),
    entry('reply', 3, 'reply'),
    entry('waits', 4, 'mine', { until: Infinity }),
    entry('late', 5, 'mine', { until: 12 * minute }),
    entry('end', 9),
    entry('its reply', 12, 'reply'),
  ];
  const { past, since } = parted(entries, 9 * minute);
  assert.deepEqual([keys(past), keys(since)], [['answered', 'reply'], ['waits', 'late', 'end', 'its reply']]);
});

test('An agent that has said nothing yet shows the last message of the owner and what came since', () => {
  const entries = [
    entry('brief', 0, 'brief'),
    entry('before', 2, 'mine', { until: 3 * minute }),
    entry('its reply', 3, 'reply'),
    entry('last', 5, 'mine'),
    entry('step', 6, 'step'),
  ];
  const { past, since } = parted(entries);
  assert.deepEqual([keys(past), keys(since)], [['brief', 'before', 'its reply'], ['last', 'step']]);
  assert.deepEqual(keys(parted([entry('brief', 0, 'brief'), entry('step', 1, 'step')]).since), []);
});

test('The time of work leaves the silences out, and says when there is more of it', () => {
  const at = (...times) => times.map((time) => time * minute);
  assert.equal(worked(at(0, 10, 12, 20, 28), false), '28 min de travail');
  assert.equal(worked(at(0, 5, 125, 130), false), '10 min de travail');
  assert.equal(worked(at(0, 5, 125, 130), true), 'Plus de 10 min de travail');
  assert.equal(worked(at(...Array.from({ length: 13 }, (_, i) => i * 10)), false), '2 h de travail');
  assert.equal(worked(at(...Array.from({ length: 13 }, (_, i) => i * 10), 125), false), '2 h 05 de travail');
  assert.equal(worked(at(0, 0.5), false), 'Moins d’une minute de travail');
  assert.equal(worked(at(3), true), 'Plus d’une minute de travail');
  assert.equal(worked([], false), 'Moins d’une minute de travail');
});
