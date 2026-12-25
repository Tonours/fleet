import assert from 'node:assert/strict';
import { test } from 'node:test';

process.env.TZ = 'Europe/Paris';
const { headline } = await import('../src/opening.ts');

const saturdayMorning = '2026-12-12T07:45:00.000Z';
const ago = (minutes) => new Date(Date.parse(saturdayMorning) - minutes * 60_000).toISOString();
const page = (items = [], more = 0) => ({ items, more });
const ask = (count) =>
  Array.from({ length: count }, (_, i) => ({ id: 'q' + i, asker: 'a', text: 'Oui ?', createdAt: ago(i) }));
const checks = (count) => Array.from({ length: count }, () => ({ agent: 'a', summary: 'Une proposition' }));

const makeBoard = ({ questions = [], proposals = [], needsYou, desktop, ...rest } = {}) => ({
  at: saturdayMorning,
  paused: false,
  sources: [{ name: 'github', stale: false, readAt: ago(1) }],
  needsYou: {
    questions: page(questions),
    proposals: page(proposals),
    unknown: page(),
    blocked: page(),
    trust: page(),
    ...needsYou,
  },
  threads: page(),
  prs: { total: 0, read: 0, requests: [] },
  desktop: { moreLive: 0, moreWork: 0, watchMore: 0, requestsMore: 0, ...desktop },
  ...rest,
});
const head = (overrides, options) =>
  headline({ board: makeBoard(overrides), now: saturdayMorning, opened: saturdayMorning, ...options });

test('AC-4 · the headline counts what waits, in words', () => {
  for (const [decisions, others, expected] of [
    [0, 0, 'Rien ne t’attend.'],
    [1, 0, 'Une décision t’attend.'],
    [2, 0, 'Deux décisions t’attendent.'],
    [0, 1, 'Une vérification t’attend.'],
    [1, 1, 'Une décision et une vérification t’attendent.'],
    [2, 1, 'Deux décisions et une vérification t’attendent.'],
    [16, 0, 'Seize décisions t’attendent.'],
    [17, 2, '17 décisions et deux vérifications t’attendent.'],
  ])
    assert.equal(head({ questions: ask(decisions), proposals: checks(others) }).text, expected);
});

test('AC-4 · every kind of check is counted beside the decisions', () => {
  const needsYou = {
    questions: page(ask(8)),
    unknown: page([{ agent: 'slack', summary: 'Envoi incertain' }]),
    blocked: page([{ name: 'export' }]),
    trust: page([{ project: 'api' }, { project: 'api' }], 1),
  };
  assert.deepEqual(head({ needsYou }), {
    text: 'Huit décisions et quatre vérifications t’attendent.',
    leftOut: 'Une demande n’est pas dans ce relevé.',
  });
});

test('AC-4 · an answer given here no longer waits, and the last one says so', () => {
  const after = (committed) => head({ questions: ask(2) }, { opened: null, answered: true, committed }).text;
  assert.equal(after(['q0']), 'Une décision t’attend.');
  assert.equal(after(['q0', 'q1']), 'Plus rien ne t’attend.');
});

test('AC-4 · only the first opening of the day says hello', () => {
  for (const [opened, expected] of [
    [null, 'Bonjour. Une décision t’attend.'],
    ['2026-12-11T22:59:00.000Z', 'Bonjour. Une décision t’attend.'],
    ['2026-12-11T23:01:00.000Z', 'Une décision t’attend.'],
  ])
    assert.equal(head({ questions: ask(1) }, { opened }).text, expected, String(opened));
  assert.equal(head({}, { opened: null }).text, 'Bonjour. Rien ne t’attend.');
});

test('AC-5 · « Rien ne t’attend » needs a complete and fresh reading', () => {
  assert.equal(head({}).text, 'Rien ne t’attend.');
  const github = (source) => ({ sources: [{ name: 'github', stale: false, readAt: ago(1), ...source }] });
  for (const [name, overrides, options] of [
    ['a late source', github({ stale: true })],
    ['a source never read', github({ readAt: null })],
    ['no source', { sources: [] }],
    ['no PR', { prs: null }],
    ['PRs left to read', { prs: { total: 3, read: 2, requests: [] } }],
    ['subjects left out', { threads: page([], 1) }],
    ['a request left out', { needsYou: { questions: page([], 1) } }],
    ['agents left out', { desktop: { moreLive: 1 } }],
    ['a pause', { paused: true }],
    ['a lost connection', {}, { error: 'offline' }],
  ]) {
    assert.equal(head(overrides, options).text, 'Rien ne t’attend dans ce relevé.', name);
    assert.equal(
      head(overrides, { ...options, answered: true }).text,
      'Plus rien ne t’attend dans ce relevé.',
      name,
    );
  }
});

test('AC-5 · a request left out of the reading is said in a sentence, even beside one that waits', () => {
  const left = (questions, trust) => ({
    needsYou: { questions: page(ask(1), questions), trust: page([], trust) },
  });
  assert.deepEqual(head(left(0, 0)), { text: 'Une décision t’attend.', leftOut: null });
  assert.equal(head(left(1, 0)).leftOut, 'Une demande n’est pas dans ce relevé.');
  assert.equal(head(left(2, 1)).leftOut, 'Trois demandes ne sont pas dans ce relevé.');
});
