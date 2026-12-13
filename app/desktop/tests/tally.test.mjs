import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parts, tally } from '../src/tally.ts';

const proofs = (...results) => results.map((result) => ({ check: { result } }));
const repeat = (n) => Array(n).fill({});

test('the balance counts what was received and nothing else', () => {
  for (const [current, again, expected] of [
    [['passed'], 0, '1 réussi'],
    [['passed', 'blocked', 'passed'], 0, '2 réussis · 1 bloqué'],
    [
      ['untested', 'failed', 'blocked', 'failed', 'blocked'],
      3,
      '2 en échec · 2 bloqués · 1 à vérifier · 3 à rejouer',
    ],
    [[], 0, 'Aucun scénario vérifié sur cette révision'],
    [[], 12, 'Aucun scénario vérifié sur cette révision · 12 à rejouer'],
    // The daemon stops at 13: the exact number is not known.
    [[], 13, 'Aucun scénario vérifié sur cette révision · plus de 12 à rejouer'],
  ])
    assert.equal(tally({ current: proofs(...current), repeat: repeat(again) }), expected);
  assert.equal(tally({ current: proofs('passed') }), '1 réussi');
});

test('G11 · each count carries the tone of what it counts', () => {
  const view = {
    current: proofs('untested', 'failed', 'blocked', 'passed', 'passed'),
    repeat: repeat(2),
  };
  assert.deepEqual(parts(view), [
    { text: '2 réussis', tone: 'success' },
    { text: '1 en échec', tone: 'destructive' },
    { text: '1 bloqué', tone: 'warning' },
    { text: '1 à vérifier', tone: 'muted' },
    { text: '2 à rejouer', tone: 'muted' },
  ]);
  assert.deepEqual(parts({ current: [], repeat: [] }), [
    { text: 'Aucun scénario vérifié sur cette révision', tone: 'muted' },
  ]);
  assert.equal(
    tally(view),
    parts(view)
      .map((part) => part.text)
      .join(' · '),
  );
});
