import assert from 'node:assert/strict';
import { test } from 'node:test';
import { flowOf, leftOf, provedOf, stateOf } from '../src/flow.ts';
import {
  canSetAside, contradicted, everyOtherGiven, fixBody, forgetsAside, objectionStamp, readAside, reviewRuns, withAside, writeAside,
} from '../src/settle.ts';
import { evidence, only, order } from './factory.ts';

const headA = 'a'.repeat(40);
const headB = 'b'.repeat(40);
const pr = { number: 64, url: 'https://github.com/acme/web/pull/64', weakened: [], head: headA, checks: [{ name: 'tests', state: 'passed' }] };
const settle = (n = 1) =>
  `${n} blocking ${n > 1 ? 'objections' : 'objection'} that only its agent answered: \`fleet order retry tva\` has the change checked again, or merge its PR on GitHub as it is`;

const contested = (own = {}) =>
  order('tva', 'reviewing', 1000, {
    who: 'owner',
    hold: settle(1),
    action: settle(1),
    pr,
    evidence: evidence({ 'review.logic': only('logic') }),
    tally: { ...order('tva', 'reviewing', 1000).tally, versions: 2, logic: 2, threat: 1 },
    ...own,
  });

test('objectionStamp identifies an objection by commit (or movedAt), version and review rounds', () => {
  const base = contested();
  const s = objectionStamp(base);
  assert.equal(s, `${headA}|2|2|1`);
  assert.equal(objectionStamp({ ...base, movedAt: 9999 }), s, 'movedAt alone does not change stamp when head is known');
  assert.notEqual(objectionStamp({ ...base, pr: { ...pr, head: headB } }), s);
  assert.notEqual(objectionStamp({ ...base, tally: { ...base.tally, versions: 3 } }), s);
  assert.notEqual(objectionStamp({ ...base, tally: { ...base.tally, logic: 3 } }), s);
  assert.notEqual(objectionStamp({ ...base, tally: { ...base.tally, threat: 2 } }), s);

  const noHead = contested({ pr: { ...pr, head: undefined }, movedAt: 5000 });
  assert.equal(objectionStamp(noHead), '5000|2|2|1');
  assert.notEqual(objectionStamp({ ...noHead, movedAt: 6000 }), '5000|2|2|1');
});

test('canSetAside and forgetsAside enforce that nothing set aside outlives its version, round or running review', () => {
  const base = contested();
  const stamp = objectionStamp(base);
  assert.equal(canSetAside(base), true);
  assert.equal(forgetsAside(base, stamp), false);

  assert.equal(canSetAside(contested({ pr: null })), false);
  assert.equal(canSetAside(contested({ closedAt: 2000, phase: 'delivered', who: 'nobody' })), false);
  assert.equal(canSetAside(contested({ suspended: 'Plus tard', who: 'nobody' })), false);
  assert.equal(canSetAside(contested({ who: 'github', action: 'checks.required: tests runs', hold: null })), false);

  const running = contested({ who: 'fleet', hold: null, action: 'review.logic: round 3 runs', evidence: evidence({ 'review.logic': { state: 'waiting', why: 'round 3 runs' } }) });
  assert.equal(reviewRuns(running), true);
  assert.equal(canSetAside(running), false);
  assert.equal(forgetsAside(running, stamp), true);

  // Another version, commit or review round forgets it.
  assert.equal(forgetsAside(contested({ pr: { ...pr, head: headB } }), stamp), true);
  assert.equal(forgetsAside(contested({ tally: { ...base.tally, versions: 3 } }), stamp), true);
  assert.equal(forgetsAside(contested({ tally: { ...base.tally, logic: 3 } }), stamp), true);
  assert.equal(forgetsAside(contested({ tally: { ...base.tally, threat: 2 } }), stamp), true);
  assert.equal(forgetsAside(contested({ closedAt: 2000, phase: 'delivered', who: 'nobody' }), stamp), true);
  assert.equal(forgetsAside(contested({ suspended: 'Later', who: 'nobody' }), stamp), true);
  assert.equal(forgetsAside(contested({ who: 'github', hold: null, action: 'checks.required: tests runs' }), stamp), true);
  assert.equal(forgetsAside(contested({ who: 'agent', hold: null, action: 'its agent builds the change' }), stamp), true);

  // A transient PR reread after daemon restart does not apply setAside while rereading, and does not prematurely erase it.
  const rereading = contested({ who: 'fleet', action: 'reads the PR again after its start', stale: true, hold: null });
  assert.equal(canSetAside(rereading), false);
  assert.equal(forgetsAside(rereading, stamp), false);
  assert.equal(withAside(rereading, { [base.id]: stamp }).setAside, undefined);
});

test('a set-aside objection unlocks merge truthfully in stateOf, flowOf, leftOf and provedOf', () => {
  const base = contested({
    evidence: evidence({
      'review.logic': only('logic'),
      'base.current': { state: 'missing', why: 'main moved: merge it into the branch' },
      'plan.archived': { state: 'missing', why: 'the plan is not archived with `fleet order archive <path>`' },
    }),
  });
  const stamp = objectionStamp(base);
  const enriched = withAside(base, { [base.id]: stamp });
  assert.equal(enriched.setAside, true);

  const state = stateOf(enriched, 'Claude');
  assert.equal(state.act, 'Fusionner');
  assert.equal(state.word, 'Objection écartée');
  assert.equal(state.mark, 'warning');
  assert.ok(!/Prêt|Il ne manque que ta fusion|pas encore/i.test(`${state.word} ${state.now} ${state.then}`));
  assert.match(state.now, /ne sort pas cette PR du brouillon/);
  assert.match(state.now, /GitHub/);

  const flow = flowOf(enriched);
  assert.equal(flow.at, 4);
  assert.equal(flow.steps[3].mark, 'stopped', 'review step is never green when set aside');
  assert.equal(flow.steps[4].mark, 'mine');

  const left = leftOf(enriched);
  assert.ok(left.some(({ says, tone }) => says === 'Objection écartée ici' && tone === 'warning'));
  assert.ok(left.some(({ says, to, tone }) => says === 'Branche non mise à jour' && to === 'checking' && tone === 'warning'));
  assert.ok(left.some(({ says, to, tone }) => says === 'Plan non archivé' && to === 'reviewing' && tone === 'warning'));
  assert.ok(!left.some(({ says, brief }) => /pas encore/i.test(`${says} ${brief}`)));

  const proved = provedOf(enriched);
  assert.ok(!proved.some((line) => line.includes('rien de bloquant')), 'never claims the review passed');

  // Contradicted expectation uses "Écart accepté" and "Écart accepté ici".
  const off = withAside(
    contested({ expectations: [{ name: 'expected', text: 'Le total suit les lignes.', state: 'contradicted', place: 'total.ts:22' }] }),
    { [base.id]: stamp },
  );
  assert.equal(contradicted(off), true);
  assert.equal(stateOf(off, 'Claude').word, 'Écart accepté');
  assert.ok(leftOf(off).some(({ says, tone }) => says === 'Écart accepté ici' && tone === 'warning'));
});

test('fixBody preserves the owner note and counts abbreviated objections without exceeding 8192 bytes', () => {
  const bytes = (text) => new TextEncoder().encode(text).length;
  const ownerNote = 'Garde exactement ma consigne de test sur les redirections internes.';
  const reviews = [
    {
      axis: 'logic',
      round: 2,
      head: headA,
      omitted: 0,
      notReviewed: [],
      findings: [
        { severity: 'high', text: 'Courte objection gardée entière.' },
        { severity: 'high', text: `Très longue objection logique : ${'é'.repeat(3000)}` },
        { severity: 'high', text: `Deuxième longue objection logique : ${'à'.repeat(3000)}` },
      ],
      questions: [],
    },
  ];
  const body = fixBody(reviews, ownerNote);
  assert.ok(bytes(body) <= 8192, `expected <= 8192 bytes, got ${bytes(body)}`);
  assert.ok(body.includes(ownerNote), 'owner note must be preserved verbatim');
  assert.ok(body.includes('Courte objection gardée entière.'), 'short finding stays intact');
  assert.match(body, /2 objections abrégées/);

  // Even 200 findings stay within 8192 bytes and preserve the owner note.
  const many = [
    {
      axis: 'threat',
      round: 2,
      head: headA,
      omitted: 0,
      notReviewed: [],
      findings: Array.from({ length: 200 }, (_, i) => ({ severity: 'high', text: `Objection ${i} : ${'x'.repeat(120)}` })),
      questions: [],
    },
  ];
  const huge = fixBody(many, ownerNote);
  assert.ok(bytes(huge) <= 8192, `expected <= 8192 bytes for 200 findings, got ${bytes(huge)}`);
  assert.ok(huge.includes(ownerNote));
  assert.match(huge, /\d+ objections abrégées/);
});

test('everyOtherGiven distinguishes "Prêt, sauf une objection" from "Une objection"', () => {
  assert.equal(everyOtherGiven(contested()), true);
  assert.equal(everyOtherGiven(contested({ evidence: evidence({ 'review.logic': only('logic'), 'plan.archived': { state: 'missing' } }) })), false);
  assert.equal(everyOtherGiven(contested({ caution: 'main requires no check on GitHub' })), false);
  assert.equal(everyOtherGiven(contested({ pr: { ...pr, weakened: ['a.test.ts (deleted)'] } })), false);
});

test('readAside and writeAside safely serialize and ignore invalid entries', () => {
  assert.deepEqual(readAside(null), {});
  assert.deepEqual(readAside('not-json'), {});
  assert.deepEqual(readAside('[]'), {});
  assert.deepEqual(readAside('{"a":"1","b":2}'), { a: '1' });
  assert.equal(writeAside({}), null);
  assert.equal(writeAside({ tva: 'h|2|2|1' }), '{"tva":"h|2|2|1"}');
});

test('fixBody summarizes grave findings and appends the owner note', () => {
  const reviews = [
    {
      axis: 'logic', round: 2, head: headA, omitted: 0, notReviewed: [],
      findings: [{ severity: 'high', text: 'Rounding mismatch.' }, { severity: 'low', text: 'Minor style.' }],
      questions: [],
    },
  ];
  assert.equal(
    fixBody(reviews, 'Arrondis ligne par ligne.'),
    'Corrige cette objection de la relecture dans une autre version :\n- Relecture de la logique : Rounding mismatch.\n\nArrondis ligne par ligne.',
  );
  assert.equal(fixBody([], ''), 'Corrige l’objection de la relecture dans une autre version.');
});
