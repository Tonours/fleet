import assert from 'node:assert/strict';
import test from 'node:test';
import { byDay, byProject, doneToday, eveningAct, eveningTitle, finishedProjects, finishedTitle, returnTitle, settledLine, willHalt } from '../src/leave.ts';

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
  const orders = [
    orderRow('obj', { hold: contested, action: contested }),
    orderRow('aside', { hold: contested, action: contested, setAside: true }),
    orderRow('ready', { phase: 'ready', hold: null, action: 'merge PR #61 on GitHub' }),
  ];
  assert.equal(willHalt(work({ gesture: 'answer', act: 'Répondre' }), orders), true);
  assert.equal(willHalt(work({ gesture: 'free', act: 'Voir ce qui bloque' }), orders), true);
  assert.equal(willHalt(work({ gesture: 'merge', act: 'Lire et trancher', order: 'obj' }), orders), true);
  // H1: objection with unsent correction (act rewritten to Relire les corrections) still halts.
  assert.equal(willHalt(work({ gesture: 'merge', act: 'Relire les corrections', order: 'obj' }), orders), true);
  assert.equal(willHalt(work({ gesture: 'merge', act: 'Relire les corrections', order: 'aside' }), orders), false);
  assert.equal(willHalt(work({ gesture: 'merge', act: 'Lire et fusionner', order: 'ready' }), orders), false);
  assert.equal(willHalt(work({ gesture: 'read', act: 'Relire la PR' }), orders), false);
});

test('eveningTitle counts halting works and handles outage, pause, and incomplete readings truthfully', () => {
  assert.equal(eveningTitle(0, false), 'Rien ne s’arrêtera cette nuit sans toi');
  assert.equal(eveningTitle(0, false, false), 'Rien ne s’arrêtera cette nuit sans toi dans ce relevé');
  assert.equal(eveningTitle(1, false), 'Un travail s’arrêtera cette nuit sans toi');
  assert.equal(eveningTitle(2, false), 'Deux travaux s’arrêteront cette nuit sans toi');
  assert.equal(eveningTitle(0, true), 'La commande de Fleet est à l’arrêt');
  // L1: a breakdown never "stops" alongside works.
  assert.equal(eveningTitle(1, true), 'La commande de Fleet est à l’arrêt, et un travail s’arrêtera aussi sans toi');
  assert.equal(eveningTitle(2, true), 'La commande de Fleet est à l’arrêt, et deux travaux s’arrêteront aussi sans toi');
  // H2: with Fleet paused, never say nothing stops.
  assert.equal(eveningTitle(0, false, true, true), 'Les travaux sont à l’arrêt tant que Fleet est en pause');
  assert.equal(eveningTitle(1, false, true, true), 'Les travaux sont à l’arrêt tant que Fleet est en pause, et un travail t’attend');
  assert.equal(eveningTitle(2, false, true, true), 'Les travaux sont à l’arrêt tant que Fleet est en pause, et deux travaux t’attendent');
});

test('eveningAct picks direct retry only when retryable, otherwise opens with truthful verb from order state', () => {
  const orders = [orderRow('obj', { hold: contested, action: contested })];
  assert.deepEqual(eveningAct(work({ gesture: 'free' }), true, orders), { kind: 'retry', label: 'Relancer' });
  assert.deepEqual(eveningAct(work({ gesture: 'free' }), false, orders), { kind: 'open', label: 'Débloquer' });
  assert.deepEqual(eveningAct(work({ gesture: 'merge', act: 'Relire les corrections', order: 'obj' }), false, orders), { kind: 'open', label: 'Trancher' });
  assert.deepEqual(eveningAct(work({ gesture: 'answer', act: 'Répondre' }), false, orders), { kind: 'open', label: 'Répondre' });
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

test('finishedProjects merges known projects and closed-order projects without duplicates', () => {
  assert.deepEqual(
    finishedProjects(
      [{ project: 'factures' }, { project: 'docs' }, { project: 'portail' }],
      ['portail', 'clients', 'factures'],
    ),
    ['portail', 'clients', 'factures', 'docs'],
  );
});

test('finishedTitle reports exact totals when complete, au moins when paginated, and unavailable when unread', () => {
  assert.equal(finishedTitle(0, false, null), 'Aucun travail fini');
  assert.equal(finishedTitle(0, false, null, false), 'Travaux finis indisponibles');
  assert.equal(finishedTitle(0, false, 'portail'), 'Aucun travail fini dans portail');
  assert.equal(finishedTitle(0, true, 'portail'), 'Aucun travail fini chargé dans portail');
  assert.equal(finishedTitle(1, false, null), 'Un travail fini');
  assert.equal(finishedTitle(17, false, null), '17 travaux finis');
  assert.equal(finishedTitle(4, false, 'portail'), 'Quatre travaux finis dans portail');
  assert.equal(finishedTitle(25, true, null), 'Au moins 25 travaux finis');
  assert.equal(finishedTitle(5, true, 'factures'), 'Au moins 5 travaux finis dans factures');
});

test('byDay groups closed orders by local calendar day newest first', () => {
  const ref = new Date(2026, 0, 15, 10, 0, 0).toISOString();
  const a = { id: 'a', closedAt: new Date(2026, 0, 15, 9, 10, 0).getTime() };
  const b = { id: 'b', closedAt: new Date(2026, 0, 14, 21, 5, 0).getTime() };
  const c = { id: 'c', closedAt: new Date(2026, 0, 14, 15, 0, 0).getTime() };
  const groups = byDay([a, b, c], ref);
  assert.deepEqual(
    groups.map((g) => [g.label, g.rows.map((r) => r.id)]),
    [
      ['Aujourd’hui', ['a']],
      ['Hier', ['b', 'c']],
    ],
  );
});
