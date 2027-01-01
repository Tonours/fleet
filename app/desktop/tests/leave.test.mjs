import assert from 'node:assert/strict';
import test from 'node:test';
import { byProject, doneToday, eveningAct, eveningTitle, returnTitle, settledLine, willHalt } from '../src/leave.ts';

const work = (overrides = {}) => ({
  key: 'w1',
  name: 'Travail',
  project: 'portail',
  mark: 'attention',
  says: 'Attend ta réponse.',
  word: 'Une question',
  gesture: 'answer',
  act: 'Répondre',
  asks: [],
  leads: { to: 'order', id: 'o1' },
  ...overrides,
});

const orderRow = (id, overrides = {}) => ({
  id,
  project: 'factures',
  slug: id,
  title: 'Travail',
  phase: 'reviewing',
  who: 'owner',
  hold: null,
  action: 'merge PR #61 on GitHub',
  closedAt: null,
  suspended: null,
  pr: { number: 61, url: 'https://github.com/atelier/factures/pull/61', weakened: [] },
  evidence: [],
  ...overrides,
});

const contested =
  '1 blocking objection that only its agent answered: `fleet order retry <id>` has the change checked again, or merge its PR on GitHub as it is';

test('returnTitle counts waiting works and highlights merges when present', () => {
  const orders = [
    orderRow('o5', { hold: contested, action: contested }),
  ];
  const waits = [
    work({ key: '1', gesture: 'answer', act: 'Répondre' }),
    work({ key: '2', gesture: 'merge', act: 'Lire et fusionner', order: 'o2' }),
    work({ key: '3', gesture: 'merge', act: 'Lire et fusionner', order: 'o3' }),
    work({ key: '4', gesture: 'merge', act: 'Lire et fusionner', order: 'o4' }),
    work({ key: '5', gesture: 'merge', act: 'Lire et trancher', order: 'o5' }),
    work({ key: '6', gesture: 'free', act: 'Voir ce qui bloque' }),
  ];
  assert.equal(returnTitle({ waits }, true, orders), 'Six travaux t’attendent, dont trois à fusionner');
});

test('M1: objection with unsent correction (act rewritten) is never counted as ready to merge', () => {
  const orders = [
    orderRow('tva', { hold: contested, action: contested }),
    orderRow('aside', { hold: contested, action: contested, setAside: true }),
  ];
  const objWithDraft = work({
    key: 't-tva',
    project: 'factures',
    gesture: 'merge',
    act: 'Relire les corrections',
    order: 'tva',
  });
  assert.equal(returnTitle({ waits: [objWithDraft] }, true, orders), 'Un travail t’attend');
  assert.deepEqual(
    byProject([objWithDraft], orders).map((g) => [g.key, g.summary]),
    [['factures', 'Une objection à trancher']],
  );

  // When the owner set the objection aside, it IS ready to merge.
  const setAsideWork = work({
    key: 't-aside',
    project: 'factures',
    gesture: 'merge',
    act: 'Relire les corrections',
    order: 'aside',
  });
  assert.equal(returnTitle({ waits: [setAsideWork] }, true, orders), 'Un travail est prêt à fusionner');
});

test('returnTitle handles all-merge, no-merge, outage, and empty lists truthfully', () => {
  const merges = [
    work({ key: '1', gesture: 'merge', act: 'Lire et fusionner' }),
    work({ key: '2', gesture: 'merge', act: 'Lire et fusionner' }),
  ];
  assert.equal(returnTitle({ waits: merges }), 'Deux travaux sont prêts à fusionner');
  assert.equal(returnTitle({ waits: [merges[0]] }), 'Un travail est prêt à fusionner');
  assert.equal(returnTitle({ waits: [] }), 'Rien ne t’attend');
  assert.equal(returnTitle({ waits: [] }, false), 'Rien ne t’attend dans ce relevé');
  assert.equal(
    returnTitle({ waits: [work()], outage: { held: [], since: 0 } }),
    'Une panne et un travail t’attendent',
  );
  assert.equal(
    returnTitle({ waits: [], outage: { held: [], since: 0 } }),
    'Une panne t’attend',
  );
});

test('byProject groups works by project preserving urgency order and summarizes real gestures', () => {
  const orders = [orderRow('o5', { hold: contested, action: contested })];
  const waits = [
    work({ key: '1', project: 'portail', gesture: 'answer', act: 'Répondre' }),
    work({ key: '2', project: 'factures', gesture: 'merge', act: 'Lire et fusionner', order: 'o2' }),
    work({ key: '3', project: 'portail', gesture: 'merge', act: 'Lire et fusionner', order: 'o3' }),
    work({ key: '4', project: 'portail', gesture: 'merge', act: 'Lire et fusionner', order: 'o4' }),
    work({ key: '5', project: 'factures', gesture: 'merge', act: 'Lire et trancher', order: 'o5' }),
    work({ key: '6', project: undefined, gesture: 'free', act: 'Voir ce qui bloque' }),
  ];
  const groups = byProject(waits, orders);
  assert.deepEqual(
    groups.map((g) => [g.key, g.label, g.summary, g.works.map((w) => w.key)]),
    [
      ['portail', 'portail', 'Une question, deux prêts à fusionner', ['1', '3', '4']],
      ['factures', 'factures', 'Un prêt à fusionner, une objection à trancher', ['2', '5']],
      ['', 'Sans projet', 'Un travail bloqué', ['6']],
    ],
  );
});

test('settledLine describes only what decided actually holds', () => {
  assert.equal(settledLine({ proposals: 0, items: [] }), null);
  assert.equal(
    settledLine({
      proposals: 0,
      items: [
        { id: '1', at: '2026-01-01T00:00:00Z', by: 'chief', thread: null, asker: null, question: 'Q', answer: 'A', why: null },
        { id: '2', at: '2026-01-01T00:00:00Z', by: 'chief', thread: null, asker: null, question: 'Q', answer: 'A', why: null },
      ],
    }),
    'Le Chief a tranché deux questions pour toi.',
  );
  assert.equal(
    settledLine({ proposals: 3, items: [] }),
    'Le Chief a trié trois propositions pour toi.',
  );
});

test('willHalt selects questions, blocks, and blocking objections, never ready merges or reviews', () => {
  assert.equal(willHalt(work({ gesture: 'answer', act: 'Répondre' })), true);
  assert.equal(willHalt(work({ gesture: 'free', act: 'Voir ce qui bloque' })), true);
  assert.equal(willHalt(work({ gesture: 'merge', act: 'Lire et trancher' })), true);
  assert.equal(willHalt(work({ gesture: 'merge', act: 'Lire et fusionner' })), false);
  assert.equal(willHalt(work({ gesture: 'read', act: 'Relire la PR' })), false);
});

test('eveningTitle counts halting works and handles outage and incomplete readings truthfully', () => {
  assert.equal(eveningTitle(0, false), 'Rien ne s’arrêtera cette nuit sans toi');
  assert.equal(eveningTitle(0, false, false), 'Rien ne s’arrêtera cette nuit sans toi dans ce relevé');
  assert.equal(eveningTitle(1, false), 'Un travail s’arrêtera cette nuit sans toi');
  assert.equal(eveningTitle(2, false), 'Deux travaux s’arrêteront cette nuit sans toi');
  assert.equal(eveningTitle(0, true), 'La commande de Fleet est à l’arrêt');
  assert.equal(eveningTitle(2, true), 'Une panne et deux travaux s’arrêteront cette nuit sans toi');
});

test('eveningAct picks direct retry only when retryable, otherwise opens with truthful verb', () => {
  assert.deepEqual(eveningAct(work({ gesture: 'free' }), true), { kind: 'retry', label: 'Relancer' });
  assert.deepEqual(eveningAct(work({ gesture: 'free' }), false), { kind: 'open', label: 'Débloquer' });
  assert.deepEqual(eveningAct(work({ gesture: 'merge', act: 'Lire et trancher' }), false), { kind: 'open', label: 'Trancher' });
  assert.deepEqual(eveningAct(work({ gesture: 'answer', act: 'Répondre' }), false), { kind: 'open', label: 'Répondre' });
});

test('doneToday keeps only orders closed on the local calendar day and flags possible truncation', () => {
  const ref = new Date(2026, 0, 14, 18, 40, 0).toISOString();
  const today1 = { id: 'o1', closedAt: new Date(2026, 0, 14, 16, 20, 0).getTime() };
  const today2 = { id: 'o2', closedAt: new Date(2026, 0, 14, 11, 8, 0).getTime() };
  const yesterday = { id: 'o3', closedAt: new Date(2026, 0, 13, 22, 0, 0).getTime() };

  const exact = doneToday([today1, today2, yesterday], ref, true);
  assert.deepEqual(exact.rows.map((r) => r.id), ['o1', 'o2']);
  assert.equal(exact.more, false);

  const partial = doneToday([today1, today2], ref, true);
  assert.deepEqual(partial.rows.map((r) => r.id), ['o1', 'o2']);
  assert.equal(partial.more, true);

  const empty = doneToday([yesterday], ref, false);
  assert.deepEqual(empty.rows, []);
  assert.equal(empty.more, false);
});
