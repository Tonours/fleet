import assert from 'node:assert/strict';
import { test } from 'node:test';
import { activeMissions } from '../src/activity.ts';

const now = Date.parse('2026-12-13T10:00:00Z');
const member = (phase, age) => ({
  id: phase,
  state: 'working',
  stage: 'progress',
  activity: { at: new Date(now).toISOString() },
  work: {
    phase,
    nextStep: 'Ship',
    dependencies: phase === 'waiting' ? [{ kind: 'external', target: 'Design', reason: 'Approval' }] : [],
  },
  success: age == null ? null : { observed: now - 100, completed: now - age * 60000, revision: 'old' },
});
const mission = (id, ...members) => ({ id, members });

test('Code and Tests stay active together, with the most recent success across workers', () => {
  const tests = member('tests', 22);
  tests.work.correction = 'Ninth shortcut failed';
  const navigation = mission('nav', member('code', 38), tests);
  const items = [mission('other', member('waiting', 47)), mission('fresh', member('code', 6)), navigation];
  const rows = activeMissions(items, now);
  assert.deepEqual(
    rows.map((row) => row.mission.id),
    ['nav', 'fresh', 'other'],
  );
  assert.deepEqual(rows[0].phases, ['code', 'tests']);
  assert.equal(rows[0].minutes, 22);
  assert.equal(rows[0].correction, tests.work.correction);
  tests.success = { observed: now, completed: null, revision: 'new' };
  const sorted = activeMissions(items, now);
  assert.equal(sorted[1].mission, navigation);
  assert.equal(sorted[1].minutes, 0);
  assert.equal(sorted[1].success.revision, 'new');
});

test('Do not infer success from notes, future timestamps or inconsistent observations', () => {
  const worker = member('code', null);
  for (const success of [
    null,
    { observed: now + 1 },
    { observed: now - 50, completed: now },
    { observed: NaN },
    { observed: now, completed: -1 },
  ]) {
    worker.success = success;
    assert.equal(activeMissions([mission('one', worker)], now)[0].minutes, undefined);
  }
  worker.state = 'resolved';
  assert.deepEqual(activeMissions([mission('one', worker)], now), []);
});

test('Within a displayed minute, use the actual completion time before the stable ID', () => {
  const older = member('tests', 2.75);
  const recent = member('code', 2.25);
  const rows = activeMissions([mission('a', recent), mission('z', older)], now);
  assert.deepEqual(
    rows.map((row) => row.minutes),
    [2, 2],
  );
  assert.deepEqual(
    rows.map((row) => row.mission.id),
    ['z', 'a'],
  );
});

test('The timestamp includes the family result after a completed worker leaves the live window', () => {
  const active = mission('root', member('code', 47));
  active.success = member('tests', 22).success;
  assert.equal(activeMissions([active], now)[0].minutes, 22);
});
