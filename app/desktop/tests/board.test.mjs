import { test } from 'node:test';
import assert from 'node:assert/strict';
import fixture from './board.json' with { type: 'json' };
import { dateLabel, failureOf, present } from '../src/board.ts';

test('a single priority, including hidden needs in the remaining count', () => {
  const snapshot = structuredClone(fixture);
  const { questions, proposals, unknown, trust, blocked } = snapshot.needsYou;
  questions.more = 3;
  proposals.items.push({ agent: 'agent', summary: 'proposal' });
  unknown.items.push({ agent: 'agent', summary: 'uncertain' });
  trust.items.push({ project: 'project' });
  blocked.items.push({ name: 'agent' });
  assert.equal(present(snapshot).attention, 8);
  assert.deepEqual(present(snapshot).priority, { label: 'MCP', text: questions.items[0].text });
  questions.items = [];
  assert.equal(present(snapshot).priority.text, 'uncertain');
  unknown.items = [];
  assert.equal(present(snapshot).priority.text, 'proposal');
  proposals.items = [];
  assert.equal(present(snapshot).priority.text, 'agent');
  blocked.items = [];
  assert.equal(present(snapshot).priority.text, 'project');
  trust.items = [];
  assert.equal(present(snapshot).priority.label, 'Détail incomplet');
  questions.more = 0;
  assert.equal(present(snapshot).priority, null);
});

test('recent notes sort newest first without mutating the snapshot', () => {
  const snapshot = structuredClone(fixture);
  const newest = snapshot.threads.items[1];
  assert.deepEqual(present(snapshot).threads.map(t => t.id), ['t1', 't2', 't3']);
  assert.deepEqual(snapshot, fixture);
  newest.noteAt = null;
  newest.state = 'new-state';
  const thread = present(snapshot).threads[2];
  assert.equal(thread.date, newest.createdAt);
  assert.equal(thread.state, newest.state);
});

test('the six daemon thread states have French labels and new states stay readable', () => {
  for (const [state, label] of Object.entries({
    starting: 'Démarrage', working: 'En cours', blocked: 'Bloqué',
    sleeping: 'En veille', resolved: 'Terminé', failed: 'En échec', constructor: 'constructor',
  })) {
    const snapshot = structuredClone(fixture);
    snapshot.threads.items[1].state = state;
    assert.equal(present(snapshot).threads[0].state, label);
  }
});

test('only recognized errors are shown and timestamps have sensible fallbacks', () => {
  for (const reason of ['offline', 'incompatible', 'timeout', 'refused', 'invalid', 'unavailable', 'tooLarge']) {
    assert.equal(failureOf(reason), reason);
  }
  for (const reason of ['unexpected', { message: 'detail' }, null, 'constructor']) {
    assert.equal(failureOf(reason), 'offline');
  }
  assert.equal(dateLabel('garbage'), 'Date inconnue');
  const same = dateLabel(fixture.at, fixture.at);
  assert.match(same, /^\d{2}:\d{2}$/);
  assert.ok(dateLabel(fixture.at).length > same.length);
  assert.ok(dateLabel(fixture.at, '2026-10-10').length > same.length);
});
