import assert from 'node:assert/strict';
import { test } from 'node:test';

process.env.TZ = 'Europe/Paris';
const { act, headline, hold, keep, opening, plain, presentOf, since, tell } = await import('../src/opening.ts');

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
  desktop: {
    ...{ moreLive: 0, moreWork: 0, watchMore: 0, requestsMore: 0 },
    feed: { cursor: { seq: 9001, epoch: 'e', witness: 'w' } },
    ...desktop,
  },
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
    complete: false,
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
  assert.deepEqual(head(left(0, 0)), { text: 'Une décision t’attend.', leftOut: null, complete: true });
  assert.equal(head(left(1, 0)).leftOut, 'Une demande n’est pas dans ce relevé.');
  assert.equal(head(left(2, 1)).leftOut, 'Trois demandes ne sont pas dans ce relevé.');
});

const fridayEvening = '2026-12-11T18:05:00.000Z';
const minute = 60_000;
const later = (minutes) => ago(-minutes);
const pull = (number, state = 'OPEN') => ({
  number,
  state,
  url: `https://github.com/atelier/portail/pull/${number}`,
});
const pane = (state) => ({ agent: 'Iris', harness: 'claude', state });

function member(id, overrides = {}) {
  return {
    id,
    slug: id,
    project: 'Portail',
    state: 'working',
    stage: 'progress',
    fact: 'Working · last tool Bash 1m ago',
    note: null,
    session: 's-' + id,
    wake: null,
    pane: pane('working'),
    activity: { tool: 'Bash', at: ago(1), stalled: false },
    pr: null,
    ...overrides,
  };
}

const asleep = { state: 'sleeping', pane: null, session: null, activity: null, fact: 'Sleeping' };
const ready = { ...asleep, fact: '#12 · Ready to merge', pr: pull(12) };
const silentFor = (minutes) => ({ activity: { tool: 'Bash', at: ago(minutes), stalled: true } });
const closedPull = { ...asleep, state: 'resolved', stage: 'done', fact: '#12 · PR closed', pr: pull(12, 'CLOSED') };
/** What the daemon sends for a thread at each of these points. */
const presents = {
  failed: { stage: 'checks', fact: '#12 · Checks failed', pr: pull(12) },
  stopped: { ...asleep, stage: 'checks', fact: '#12 · Checks failed', pr: pull(12) },
  silent: { fact: 'Working · stalled 14 min', ...silentFor(14) },
  mute: { stage: 'checks', fact: '#12 · Checks failed · stalled 14 min', pr: pull(12), ...silentFor(14) },
  finished: { ...asleep, state: 'resolved', stage: 'done', fact: '#12 · Merged', pr: pull(12, 'MERGED') },
  closed: closedPull,
  going: {},
};

const mission = (id, members, overrides = {}) => ({
  id: 'thread:' + id,
  root: id,
  name: id,
  fact: '',
  decisions: [],
  members,
  ...overrides,
});
const alone = (id, present, overrides) =>
  mission(id, [member(id, typeof present === 'string' ? presents[present] : present)], overrides);
/** A coordinator, then its workers. */
const family = (...members) =>
  mission('c1', members.map((value, i) => member(i ? 'w' + i : 'c1', value)));
const boardOf = (missions, overrides, desktop) => makeBoard({ ...overrides, desktop: { missions, ...desktop } });

const row = (thread, overrides = {}) => ({
  thread,
  root: thread,
  label: thread,
  state: 'working',
  resolution: null,
  failed: false,
  last: 1,
  at: ago(30),
  pr: null,
  ...overrides,
});
const moves = (threads, overrides = {}) => ({
  since: fridayEvening,
  through: { seq: 9001, epoch: 'e', witness: 'w' },
  more: false,
  gap: false,
  deleted: 0,
  prs: 0,
  threads,
  ...overrides,
});
const decision = (id, overrides = {}) => ({
  id,
  at: ago(60),
  by: 'chief',
  thread: null,
  asker: 'export-csv',
  question: 'Virgule ou point-virgule ?',
  answer: 'Un point-virgule.',
  why: null,
  ...overrides,
});
const decide = (count) => ({
  proposals: 0,
  items: Array.from({ length: count }, (_, i) => decision('q' + i)),
});
const reading = (missions, threads, overrides) => ({
  board: boardOf(missions, overrides),
  moved: moves(threads),
  decided: decide(0),
});

/** Each list names its subjects, the last one that moved first. */
function scene({ still = [], decided = 0, proposals = 0, prs = 0, deleted = 0, more = false, gap = false, ...of } = {}) {
  const told = Object.entries(of).flatMap(([present, names]) => names.map((name) => [name, present]));
  const missions = [...told, ...still.map((name) => [name, 'going'])];
  return {
    board: boardOf(missions.map(([name, present]) => alone(name, present))),
    moved: moves(told.map(([name], i) => row(name, { last: 100 - i })), { prs, deleted, more, gap }),
    decided: { ...decide(decided), proposals },
  };
}
const named = (count, prefix = 'Sujet') => Array.from({ length: count }, (_, i) => `${prefix} ${i + 1}`);

const told = (message) => message?.paragraphs.map((sentences) => sentences.map(plain).join(' ')) ?? [];
const say = (input, again) => told(opening(input, again).message);
const linesOf = (input) => opening(input).column.lines;
const lines = (input) => linesOf(input).map((line) => [line.title, line.fact].filter(Boolean).join(' | '));
/** What the part of a message that reads `text` opens, by name. */
function behind(message, text) {
  const part = message.paragraphs.flat(2).find((x) => typeof x !== 'string' && x.text === text);
  assert.ok(part, `no « ${text} » in ${JSON.stringify(told(message))}`);
  const { opens } = part;
  if (opens.to === 'subjects') return opens.subjects.map((s) => s.name);
  return opens.to === 'subject' ? opens.subject.name : opens.to;
}

test('AC-4 · the last reading is told as a person says it', () => {
  const saturdayAfternoon = '2026-12-12T14:30:00Z';
  for (const [name, last, now, expected] of [
    ['this morning, read in the morning', '2026-12-12T06:10:00Z', saturdayMorning, 'Depuis 07:10'],
    ['one minute before noon', '2026-12-12T08:10:00Z', '2026-12-12T10:59:00Z', 'Depuis 09:10'],
    ['this morning, read in the afternoon', '2026-12-12T08:10:00Z', saturdayAfternoon, 'Depuis ce matin'],
    ['this morning, read at noon', '2026-12-12T08:10:00Z', '2026-12-12T11:00:00Z', 'Depuis ce matin'],
    ['noon', '2026-12-12T11:00:00Z', saturdayAfternoon, 'Depuis 12:00'],
    ['five in the morning', '2026-12-12T04:00:00Z', saturdayAfternoon, 'Depuis ce matin'],
    ['the night is not the morning', '2026-12-12T03:59:00Z', saturdayAfternoon, 'Depuis 04:59'],
    ['18:00 the day before', '2026-12-11T17:00:00Z', saturdayMorning, 'Depuis hier soir'],
    ['17:59 the day before', '2026-12-11T16:59:00Z', saturdayMorning, 'Depuis hier, 17:59'],
    ['the afternoon before', '2026-12-11T13:05:00Z', saturdayMorning, 'Depuis hier, 14:05'],
    ['two days before', '2026-12-10T19:00:00Z', saturdayMorning, 'Depuis jeudi'],
    ['three days before', '2026-12-04T09:00:00Z', '2026-12-07T09:00:00Z', 'Depuis vendredi'],
    ['six days before', '2026-12-06T09:00:00Z', saturdayMorning, 'Depuis dimanche'],
    ['the same day of last week', '2026-12-05T09:00:00Z', saturdayMorning, 'Depuis le 5 décembre'],
    ['ten days before', '2026-12-10T09:00:00Z', '2026-12-20T09:00:00Z', 'Depuis le 10 décembre'],
    ['the first of the month', '2026-12-01T09:00:00Z', saturdayMorning, 'Depuis le 1er décembre'],
    ['another month', '2026-08-10T09:00:00Z', saturdayMorning, 'Depuis le 10 août'],
    ['the clock changes that night', '2026-03-28T17:30:00Z', '2026-03-29T08:30:00Z', 'Depuis hier soir'],
    ['just after midnight, that day', '2026-03-28T17:30:00Z', '2026-03-29T22:30:00Z', 'Depuis samedi'],
  ])
    assert.equal(since(last, now), expected, name);
});

test('AC-4 · the message tells who failed, who went silent, who finished, the rest and the PRs, then the decisions apart', () => {
  const input = scene({
    going: ['Droits des invités', 'Prix avec taxe', 'Webhooks en retard'],
    closed: ['Ancien thème'],
    finished: ['Navigation au clavier', 'Photo de profil'],
    silent: ['Import des contacts'],
    failed: ['Factures en double'],
    still: named(4),
    prs: 3,
    decided: 2,
  });
  const { message } = opening(input);
  assert.deepEqual(told(message), [
    'Factures en double est en échec, son agent s’en occupe. ' +
      'Import des contacts est sans activité depuis 14 min. ' +
      'Depuis hier soir, Navigation au clavier et Photo de profil ont fini. ' +
      'Ancien thème s’arrête là. ' +
      'Trois autres avancent, quatre n’ont pas bougé. ' +
      'Trois PR ont aussi bougé.',
    'J’ai tranché deux questions pour toi.',
  ]);
  assert.deepEqual([message.at, message.opening], [saturdayMorning, true]);
});

test('AC-4 · each sentence comes only when it has something to say', () => {
  for (const [spec, expected] of [
    [{ failed: ['A'] }, ['A est en échec, son agent s’en occupe.']],
    [{ silent: ['A'] }, ['A est sans activité depuis 14 min.']],
    [{ finished: ['A'] }, ['Depuis hier soir, A a fini.']],
    [{ closed: ['A'] }, ['A s’arrête là.']],
    [{ going: ['A'] }, ['Un sujet avance.']],
    [{ going: ['A', 'B'] }, ['Deux sujets avancent.']],
    [{ going: ['A'], still: ['B'] }, ['Un sujet avance, un n’a pas bougé.']],
    [{ failed: ['A'], going: ['B'] }, ['A est en échec, son agent s’en occupe. Un autre avance.']],
    [{ still: ['A'] }, ['Un sujet n’a pas bougé.']],
    [{ still: named(4) }, ['Quatre sujets n’ont pas bougé.']],
    [{ finished: ['A'], still: named(2) }, ['Depuis hier soir, A a fini. Deux autres n’ont pas bougé.']],
    [{ prs: 1 }, ['Une PR a bougé.']],
    [{ finished: ['A'], prs: 1 }, ['Depuis hier soir, A a fini. Une PR a aussi bougé.']],
    [{ decided: 1 }, ['J’ai tranché une question pour toi.']],
    [{ proposals: 4 }, ['J’ai trié quatre propositions pour toi.']],
    [{ decided: 2, proposals: 4 }, ['J’ai tranché deux questions pour toi.']],
  ])
    assert.deepEqual(say(scene(spec)), expected);
  assert.equal(opening(scene()).message, null);
  assert.deepEqual(opening(scene({ proposals: 4 })).column.decided, {
    title: ['J’ai trié quatre propositions pour toi'],
    shown: [],
    more: null,
  });
});

test('AC-4 · no name, one, two and three, then a number, and the words never agree with a name', () => {
  const names = ['CI du portail', 'Navigation au clavier', 'Photo de profil', 'Thème sombre'];
  for (const [kind, one, several] of [
    ['failed', 'est en échec, son agent s’en occupe', 'sont en échec, leurs agents s’en occupent'],
    ['stopped', 'est en échec, son agent est arrêté', 'sont en échec, leurs agents sont arrêtés'],
    [
      'mute',
      'est en échec, son agent est sans activité depuis 14 min',
      'sont en échec, leurs agents sont sans activité depuis plus de dix minutes',
    ],
    ['silent', 'est sans activité depuis 14 min', 'sont sans activité depuis plus de dix minutes'],
    ['finished', 'a fini', 'ont fini'],
    ['closed', 's’arrête là', 's’arrêtent là'],
  ]) {
    const start = kind === 'finished' ? 'Depuis hier soir, ' : '';
    const first = (count) => say(scene({ [kind]: names.slice(0, count) }))[0];
    assert.equal(first(0), undefined);
    assert.equal(first(1), `${start}CI du portail ${one}.`);
    assert.equal(first(2), `${start}CI du portail et Navigation au clavier ${several}.`);
    assert.equal(first(3), `${start}CI du portail, Navigation au clavier et Photo de profil ${several}.`);
    assert.equal(first(4), `${start}${start ? 'quatre' : 'Quatre'} sujets ${several}.`);
  }
  assert.deepEqual(say(scene({ finished: named(12) })), ['Depuis hier soir, douze sujets ont fini.']);
  assert.deepEqual(say(scene({ finished: named(17) })), ['Depuis hier soir, 17 sujets ont fini.']);
});

test('AC-4 · a name opens its subject, and a number exactly the subjects it counts', () => {
  const going = named(5, 'Travail');
  const still = named(6, 'Calme');
  const input = scene({ failed: ['A', 'B'], finished: named(12), going, still, prs: 3, decided: 2 });
  const { message, column } = opening(input);
  assert.equal(behind(message, 'A'), 'A');
  assert.equal(behind(message, 'B'), 'B');
  assert.deepEqual(behind(message, 'douze sujets'), named(12));
  assert.deepEqual(behind(message, 'Cinq autres'), going);
  assert.deepEqual(behind(message, 'six'), still);
  assert.equal(behind(message, 'Trois PR'), 'pulls');
  assert.equal(behind(message, 'deux questions'), 'decided');
  assert.deepEqual(behind(opening(scene({ finished: ['A'], still })).message, 'Six autres'), still);
  for (const kind of ['failed', 'stopped', 'mute', 'silent', 'closed'])
    assert.deepEqual(behind(opening(scene({ [kind]: named(4) })).message, 'Quatre sujets'), named(4), kind);

  const line = (key) => column.lines.find((one) => one.key === key).opens;
  assert.deepEqual([line('done').title, line('still').title], ['Fini', 'N’ont pas bougé']);
  assert.deepEqual(line('still').subjects.map(({ name }) => name), still);
  assert.equal(message.paragraphs.flat(2).find((part) => part.text === 'deux questions').opens.decided, input.decided);
});

const ofPull12 = (fact, key = 'blocked') => ({
  prs: {
    total: 1,
    read: 1,
    requests: [],
    groups: [{ key, items: [{ repo: 'Atelier/Portail', number: 12, title: 'Exporter en CSV', fact }] }],
  },
});

test('AC-5 · a subject is told once, finished before failed, failed before silent, silent before going on', () => {
  for (const [name, value, expected, overrides] of [
    [
      'merged, its terminal still open',
      { fact: 'Finishing after merge', pr: pull(12, 'MERGED') },
      'Depuis hier soir, A a fini.',
    ],
    [
      'resolved with red checks',
      { ...asleep, state: 'resolved', fact: 'Finished', pr: pull(12) },
      'Depuis hier soir, A a fini.',
      ofPull12('Conflicts with base'),
    ],
    [
      'a failed agent',
      { ...asleep, state: 'failed', stage: 'failed', fact: 'Failed: no space' },
      'A est en échec, son agent est arrêté.',
    ],
    [
      'red checks behind a question to the Chief',
      { state: 'blocked', fact: 'le chief décide · checks failed', pr: pull(12), pane: pane('idle') },
      'A est en échec, son agent est arrêté.',
    ],
    [
      'a conflict',
      { fact: '#12 · Awaiting review', pr: pull(12) },
      'A est en échec, son agent s’en occupe.',
      ofPull12('Conflicts with base'),
    ],
    ['approved, then a conflict', ready, 'A est en échec, son agent est arrêté.', ofPull12('Conflicts with base')],
    ['silent', presents.silent, 'A est sans activité depuis 14 min.'],
    ['silent for less than an hour', silentFor(59), 'A est sans activité depuis 59 min.'],
    ['silent for an hour', silentFor(60), 'A est sans activité depuis 1 h.'],
    [
      'silent, its last sign unknown',
      { activity: { tool: null, at: null, stalled: true } },
      'A est sans activité récente.',
    ],
    ['at work', {}, 'Un sujet avance.'],
    ['asleep on its checks', { ...asleep, fact: '#12 · Checks running', pr: pull(12) }, 'Un sujet avance.'],
    [
      'a note about red checks',
      { fact: 'Working · note: Checks failed · retry (3m ago)' },
      'Un sujet avance.',
    ],
  ])
    assert.deepEqual(say(reading([alone('A', value)], [row('A')], overrides)), [expected], name);
});

test('AC-5 · a stop or a PR closed without a merge is not said finished', () => {
  const over = { ...asleep, state: 'resolved', stage: 'done' };
  const finished = 'Depuis hier soir, A a fini.';
  const stops = 'A s’arrête là.';
  for (const [value, expected, fact] of [
    [{ ...over, fact: 'Finished' }, finished, 'Travail terminé'],
    [{ ...over, fact: 'Report complete' }, finished, 'Compte rendu prêt'],
    [{ ...over, fact: 'whatever', base: '#12 · Merged' }, finished, 'PR fusionnée'],
    [{ ...over, fact: 'Saved work: 2 files', pr: pull(12, 'MERGED') }, finished, 'Travail gardé'],
    [closedPull, stops, 'PR fermée'],
    [{ ...over, fact: 'Stopped' }, stops, 'Travail arrêté'],
    [{ ...over, fact: 'Saved work: 2 files' }, stops, 'Travail gardé'],
  ]) {
    const input = reading([alone('A', value)], [row('A')]);
    assert.deepEqual(say(input), [expected], value.fact);
    assert.deepEqual(lines(input), [`A | ${fact}`]);
  }
  const { finished: merged } = presents;
  assert.deepEqual(say(reading([family(asleep, closedPull, merged)], [row('w1')])), ['Depuis hier soir, C1 a fini.']);
  assert.deepEqual(say(reading([family(asleep, closedPull, closedPull)], [row('w1')])), ['C1 s’arrête là.']);
});

test('AC-5 · a line says what failed', () => {
  const line = (value, overrides) => lines(reading([alone('A', value)], [row('A')], overrides));
  const conflict = { fact: '#12 · Awaiting review', pr: pull(12) };
  assert.deepEqual(line('stopped'), ['A | CI en échec, son agent est arrêté']);
  assert.deepEqual(line(conflict, ofPull12('Conflicts with base')), ['A | PR en conflit, son agent s’en occupe']);
  assert.deepEqual(line({ ...asleep, state: 'failed', fact: 'Failed: no space' }), [
    'A | En échec, son agent est arrêté',
  ]);
});

test('AC-5 · a subject that has recovered is not told as failed', () => {
  const failedOnce = [row('A', { failed: true })];
  const running = { fact: '#12 · Checks running', pr: pull(12) };
  assert.deepEqual(say(reading([alone('A', running)], failedOnce)), ['Un sujet avance.']);
  assert.deepEqual(say(reading([alone('A', 'finished')], failedOnce)), ['Depuis hier soir, A a fini.']);
});

test('AC-5 · « son agent s’en occupe » needs a live agent at work', () => {
  const stopped = 'A est en échec, son agent est arrêté.';
  for (const [name, value, expected] of [
    ['at work', presents.failed, 'A est en échec, son agent s’en occupe.'],
    ['asleep', presents.stopped, stopped],
    ['idle', { ...presents.failed, pane: pane('idle') }, stopped],
    ['gone', { ...presents.failed, pane: pane('gone') }, stopped],
    ['no terminal', { ...presents.failed, pane: null }, stopped],
    ['waiting for the Chief', { ...presents.failed, state: 'blocked' }, stopped],
  ])
    assert.deepEqual(say(reading([alone('A', value)], [row('A')])), [expected], name);
  const several = scene({ failed: ['A', 'B'], mute: ['C'], stopped: ['D'] });
  assert.deepEqual(say(several), [
    'D est en échec, son agent est arrêté. ' +
      'C est en échec, son agent est sans activité depuis 14 min. ' +
      'A et B sont en échec, leurs agents s’en occupent.',
  ]);
  assert.deepEqual(linesOf(several).map((line) => line.title), ['D', 'C', 'A', 'B']);
  assert.deepEqual(opening(several).threads, ['D', 'C', 'A', 'B']);
});

test('AC-4 · a PR ready to merge is finished once its agent has stopped', () => {
  const review = { ...asleep, fact: '#12 · Awaiting review', pr: pull(12) };
  const finished = 'Depuis hier soir, A a fini.';
  for (const [name, value, expected, fact, overrides] of [
    ['asleep', ready, finished, 'PR prête à fusionner'],
    ['at work', { fact: ready.fact, pr: ready.pr }, 'Un sujet avance.', 'PR prête à fusionner'],
    [
      'waiting for the Chief',
      { ...ready, state: 'blocked', fact: 'le chief décide' },
      'Un sujet avance.',
      'Attend une décision',
    ],
    ['a review to come', review, 'Un sujet avance.', 'Attend une relecture'],
    ['no review required', review, finished, 'PR prête à fusionner', ofPull12('No review required', 'merge')],
  ]) {
    const input = reading([alone('A', value)], [row('A')], overrides);
    assert.deepEqual(say(input), [expected], name);
    assert.deepEqual(lines(input), [`A | ${fact}`], name);
  }
});

test('AC-4 · a subject whose request waits is not told, and joins once it no longer waits', () => {
  const failed = ['A est en échec, son agent s’en occupe.'];
  const asking = [alone('A', 'failed', { decisions: ['q1'] })];
  const input = reading(asking, [row('A')]);
  assert.equal(opening(input).message, null);
  assert.deepEqual([lines(input), opening(input).threads], [[], []]);
  assert.deepEqual(say({ ...input, board: boardOf([alone('A', 'failed')]) }), failed);

  for (const [name, value, overrides] of [
    ['a blocked terminal', { pane: pane('blocked'), fact: 'Pane blocked' }],
    ['a question in the board of an older daemon', {}, { questions: [{ id: 'q', asker: 'Portail/A', text: 'Oui ?' }] }],
  ])
    assert.equal(opening(reading([alone('A', value)], [row('A')], overrides)).message, null, name);
  assert.equal(opening(reading(asking, [])).message, null);
});

test('AC-5 · an agent that went silent since the last reading is told, though the journal says nothing', () => {
  const lastSign = (minutesBeforeReading) => {
    const at = new Date(Date.parse(fridayEvening) - minutesBeforeReading * minute).toISOString();
    return say(reading([alone('A', { activity: { tool: null, at, stalled: true } })], []));
  };
  assert.deepEqual(lastSign(-13 * 60 - 26), ['A est sans activité depuis 14 min.']);
  assert.deepEqual(lastSign(9), ['A est sans activité depuis 13 h.']);
  assert.deepEqual(lastSign(10), ['Un sujet n’a pas bougé.']);
});

test('AC-4 · a worker is told in its mission of the snapshot, even when its root says otherwise', () => {
  const input = reading(
    [
      mission('Facturation', [member('c1'), member('w1', presents.finished)]),
      mission('Recherche', [member('w2', presents.failed)]),
    ],
    [row('w1', { root: 'c1' }), row('w2', { root: 'c1', last: 2 })],
  );
  assert.deepEqual(say(input), ['Recherche est en échec, son agent s’en occupe. Un autre avance.']);
  assert.deepEqual(behind(opening(input).message, 'Un autre'), ['Facturation']);
});

test('AC-4 · an orphan worker is told alone, and two tickets of one family together', () => {
  const orphan = reading(
    [mission('Coordination', [member('c1', presents.finished)]), mission('Orphelin', [member('w1')])],
    [row('c1'), row('w1', { last: 2 })],
  );
  assert.deepEqual(say(orphan), ['Depuis hier soir, Coordination a fini. Un autre avance.']);

  const tickets = reading(
    [family(asleep, presents.failed, presents.finished)],
    [row('w1', { root: 'c1' }), row('w2', { root: 'c1', last: 2 }), row('c1', { last: 3 })],
  );
  assert.deepEqual(say(tickets), ['C1 est en échec, son agent s’en occupe.']);
  assert.equal(linesOf(tickets).length, 1);
});

test('AC-4 · a mission without its coordinator on the board is told once', () => {
  const left = (id) => mission(id, [member('w1', presents.failed)], { root: 'c1' });
  for (const [name, thread] of [
    ['the coordinator moved', 'c1'],
    ['another of its workers moved', 'w9'],
  ]) {
    const input = reading([left('c1')], [row(thread, { root: 'c1', state: 'resolved', resolution: 'done' })]);
    assert.deepEqual(say(input), ['C1 est en échec, son agent s’en occupe.'], name);
    assert.deepEqual(linesOf(input).map(({ key }) => key), ['thread:c1'], name);
  }
});

test('AC-4 · a family is told by what all its agents do', () => {
  const { failed, finished, going, silent, stopped } = presents;
  const over = 'Depuis hier soir, C1 a fini.';
  const noSpace = { ...asleep, state: 'failed', fact: 'Failed: no space' };
  for (const [name, members, expected, thread] of [
    ['one worker left', [asleep, finished, going], 'Un sujet avance.', 'w2'],
    ['one silent, another at work', [going, silent], 'Un sujet avance.', 'c1'],
    ['nobody else at work', [asleep, silent], 'C1 est sans activité depuis 14 min.', 'w1'],
    ['a worker repairs its PR', [asleep, failed], 'C1 est en échec, son agent s’en occupe.', 'w1'],
    ['its coordinator takes care', [going, stopped], 'C1 est en échec, son agent s’en occupe.', 'c1'],
    [
      'three silent, the last sign counts',
      [asleep, { activity: { tool: null, at: null, stalled: true } }, silentFor(40), silentFor(14)],
      'C1 est sans activité depuis 14 min.',
      'w3',
    ],
    ['the coordinator silent after its workers', [silent, finished, finished], 'C1 est sans activité depuis 14 min.', 'c1'],
    ['a worker sleeps without a PR', [asleep, finished, asleep], 'Un sujet avance.', 'w2'],
    ['nobody takes care', [asleep, stopped], 'C1 est en échec, son agent est arrêté.', 'w1'],
    ['another worker is on something else', [asleep, stopped, going], 'C1 est en échec, son agent est arrêté.', 'w1'],
    ['one failure in hand, not the other', [asleep, failed, stopped], 'C1 est en échec, son agent est arrêté.', 'w2'],
    [
      'its coordinator silent, another worker busy',
      [silent, stopped, going],
      'C1 est en échec, son agent est sans activité depuis 14 min.',
      'c1',
    ],
    ['the coordinator sleeps after its workers', [asleep, finished, finished], over, 'c1'],
    ['the coordinator goes on after them', [going, finished, finished], 'Un sujet avance.', 'c1'],
    [
      'the coordinator asks the Chief after them',
      [{ ...asleep, state: 'blocked', fact: 'le chief décide' }, finished, finished],
      'Un sujet avance.',
      'c1',
    ],
    [
      'the coordinator has a PR of its own',
      [{ ...asleep, fact: '#13 · Awaiting review', pr: pull(13) }, finished, finished],
      'Un sujet avance.',
      'c1',
    ],
    ['one PR left to merge', [asleep, finished, ready], over, 'w2'],
    ['all have finished', [finished, finished], over, 'c1'],
    ['all have finished, the coordinator had no PR', [{ ...asleep, state: 'resolved', fact: 'Finished' }, finished], over, 'w1'],
    ['the coordinator failed after its workers', [noSpace, finished], 'C1 est en échec, son agent est arrêté.', 'c1'],
    ['the coordinator failed before its worker ended', [noSpace, asleep], 'C1 est en échec, son agent est arrêté.', 'c1'],
  ]) {
    const input = reading([family(...members)], [row('c1')]);
    assert.deepEqual(say(input), [expected], name);
    assert.equal(linesOf(input)[0].opens.subject.thread, thread, name);
    assert.deepEqual(opening(input).threads, [thread], name);
  }
  assert.deepEqual(lines(reading([family(asleep, asleep, { fact: 'Working' })], [row('c1')])), ['C1 | En cours']);
});

test('AC-4 · a mission without an agent, or finished long ago, is neither told nor counted', () => {
  const quiet = [mission('Sans agent', []), alone('Fini avant', 'finished')];
  assert.equal(opening(reading(quiet, [])).message, null);
  assert.deepEqual(newsOf(at(0, ...quiet), at(1, ...quiet)), []);
});

test('AC-4 · a thread the snapshot no longer has is told by its state, its end, its PR and its red checks', () => {
  const over = 'Depuis hier soir, A a fini.';
  const stops = 'A s’arrête là.';
  const stopped = 'A est en échec, son agent est arrêté.';
  const resolved = (resolution, pr = null, rest) => ({ state: 'resolved', resolution, pr, ...rest });
  const conflict = ofPull12('Conflicts with base');
  for (const [name, thread, message, line, board] of [
    ['done', resolved('done'), over, 'A | Travail terminé'],
    ['done with an open PR', resolved('done', pull(12, 'open')), over, 'A | Travail terminé'],
    ['merged', resolved('merged', pull(12, 'merged')), over, 'A | PR fusionnée'],
    ['closed', resolved('closed', pull(12, 'closed')), stops, 'A | PR fermée'],
    ['stopped', resolved('owner'), stops, 'A | Travail arrêté'],
    ['stopped after a failure', resolved('owner', null, { failed: true }), stops, 'A | Travail arrêté'],
    ['an older daemon, its PR closed', resolved(undefined, pull(12, 'closed')), stops, 'A | PR fermée'],
    ['an older daemon', resolved(undefined), over, 'A | Travail terminé'],
    ['merged, its agent still there', { pr: pull(12, 'merged') }, over, 'A | PR fusionnée'],
    ['merged after a failure', { failed: true, pr: pull(12, 'merged') }, over, 'A | PR fusionnée'],
    ['closed, its agent still there', { state: 'sleeping', pr: pull(12, 'closed') }, 'Un sujet avance.', 'A | En veille'],
    ['a failed agent', { state: 'failed' }, stopped, 'A | En échec, son agent est arrêté'],
    ['red checks', { state: 'sleeping', failed: true, pr: pull(12, 'open') }, stopped, 'A | CI en échec, son agent est arrêté'],
    ['a conflict', { state: 'sleeping', pr: pull(12, 'open') }, stopped, 'A | PR en conflit, son agent est arrêté', conflict],
    ['at work', {}, 'Un sujet avance.', 'A | En cours'],
    ['starting', { state: 'starting' }, 'Un sujet avance.', 'A | Démarrage'],
    ['asleep', { state: 'sleeping' }, 'Un sujet avance.', 'A | En veille'],
    ['waiting for the Chief', { state: 'blocked' }, 'Un sujet avance.', 'A | Attend une décision'],
  ]) {
    const input = reading([], [row('A', thread)], board);
    assert.deepEqual(say(input), [message], name);
    assert.deepEqual(lines(input), [line], name);
  }
  const wholeFamily = reading([], [
    row('w1', { root: 'c1', label: 'export-csv-api', state: 'sleeping', failed: true, last: 3 }),
    row('c1', { label: 'export-csv', state: 'resolved', resolution: 'done', last: 2 }),
  ]);
  assert.deepEqual(say(wholeFamily), ['Export csv est en échec, son agent est arrêté.']);
  const orphan = reading([], [row('w1', { root: 'c9', label: 'export-csv-api', ...resolved('done') })]);
  assert.deepEqual(say(orphan), ['Depuis hier soir, Export csv api a fini.']);
  const several = reading([], [
    row('w1', { root: 'c1', last: 1, ...resolved('done') }),
    row('B', { last: 2, ...resolved('done') }),
    row('c1', { last: 3, ...resolved('done') }),
  ]);
  assert.deepEqual(say(several), ['Depuis hier soir, C1 et B ont fini.']);
  const oneWorker = reading([family({})], [row('w1', { root: 'c1', ...resolved('done') })]);
  assert.deepEqual(say(oneWorker), ['Un sujet avance.']);
});

test('AC-5 · subjects told together have distinct names, and a review the title of its PR', () => {
  const named = (id, slug, overrides) => mission(id, [member(id, { slug, ...presents.finished, ...overrides })], { name: slug });
  const same = reading([named('a', 'PRD-1-export-csv'), named('b', 'PRD-2-export-csv')], [row('a', { last: 2 }), row('b')]);
  assert.deepEqual(say(same), ['Depuis hier soir, Export csv · PRD-1 et Export csv · PRD-2 ont fini.']);
  const alike = [named('a', 'export-csv'), named('b', 'export-csv', { project: 'Atelier' })];
  assert.deepEqual(say(reading(alike, [row('a', { last: 2 }), row('b')])), [
    'Depuis hier soir, Portail/export-csv et Atelier/export-csv ont fini.',
  ]);
  const [line] = linesOf(reading([named('a', 'PRD-1-export-csv')], [row('a')]));
  assert.deepEqual([line.title, line.whole], ['Export csv', 'Export csv · PRD-1']);

  const pr = { ...pull(12, 'merged'), title: 'feat: exporter les factures' };
  const review = row('r1', { label: 'portail-12-review', state: 'resolved', resolution: 'merged', pr });
  assert.deepEqual(say(reading([], [review])), ['Depuis hier soir, Exporter les factures a fini.']);
  assert.deepEqual(say(reading([], [{ ...review, pr: pull(12, 'merged') }])), ['Depuis hier soir, PR 12 a fini.']);
});

test('AC-6 · what was put away or left out of the list is said', () => {
  const later = 'Il y a d’autres nouvelles, je te les donne ensuite.';
  const lost = 'Une partie de l’historique manque.';
  for (const [spec, expected] of [
    [
      { finished: ['A'], going: ['B', 'C'], deleted: 3 },
      ['Depuis hier soir, A a fini. Trois autres ont été rangés depuis. Deux autres avancent.'],
    ],
    [{ finished: ['A'], deleted: 1 }, ['Depuis hier soir, A a fini. Un autre a été rangé depuis.']],
    [
      { failed: ['A'], deleted: 2 },
      ['A est en échec, son agent s’en occupe. Depuis hier soir, deux autres ont été rangés.'],
    ],
    [{ deleted: 1 }, ['Depuis hier soir, un sujet a été rangé.']],
    [
      { finished: ['A'], going: ['B'], still: ['C'], prs: 2, more: true },
      ['Depuis hier soir, A a fini. Un autre avance. Deux PR ont aussi bougé.', later],
    ],
    [{ finished: ['A'], still: ['B'], more: true }, ['Depuis hier soir, A a fini.', later]],
    [{ decided: 2, gap: true }, ['J’ai tranché deux questions pour toi.', lost]],
    [{ more: true, gap: true }, [`${later} ${lost}`]],
    [{ gap: true }, [lost]],
  ])
    assert.deepEqual(say(scene(spec)), expected);
  assert.deepEqual(lines(scene({ still: ['A'], prs: 1, deleted: 1, gap: true })), [
    'Une PR a bougé | Dans Aujourd’hui',
    'Un n’a pas bougé',
    'Un a été rangé',
    'Une partie de l’historique manque',
  ]);
  assert.deepEqual(lines(scene({ finished: ['A'], still: ['B'], deleted: 3, more: true })), [
    'A | PR fusionnée',
    'Trois ont été rangés',
    'D’autres nouvelles suivent',
  ]);
});

test('AC-4 · an opening that comes back holds the request alone when nothing ended, failed or was decided', () => {
  const quiet = [{ going: ['A'] }, { silent: ['A'] }, { prs: 2 }, { deleted: 1 }, { proposals: 1 }, { gap: true }];
  for (const spec of quiet) {
    const { message, whole } = opening(scene(spec), true);
    assert.deepEqual([message, whole], [null, false], JSON.stringify(spec));
  }
  for (const spec of [{}, { still: ['A'] }]) {
    const { message, whole } = opening(scene(spec), true);
    assert.deepEqual([message, whole], [null, true], JSON.stringify(spec));
  }
  /** What is left out of the list needs a mark to come: it is told, however quiet the rest. */
  for (const spec of [{ finished: ['A'] }, { failed: ['A'] }, { closed: ['A'] }, { decided: 1 }, ...quiet.map((one) => ({ ...one, more: true }))]) {
    assert.deepEqual(say(scene(spec), true), say(scene(spec)), JSON.stringify(spec));
    assert.equal(opening(scene(spec), true).whole, true, JSON.stringify(spec));
  }
});

test('AC-6 · an opening that comes back still names or counts all that its mark covers', () => {
  const input = scene({ finished: ['A'], going: ['B'], still: ['C'], prs: 1 });
  const [text] = say(input, true);
  assert.equal(text, 'Depuis hier soir, A a fini. Un autre avance, un n’a pas bougé. Une PR a aussi bougé.');
});

test('AC-4 · the third column tells the same facts in the same order, one line each', () => {
  const { column } = opening(
    scene({
      going: ['Prix avec taxe'],
      closed: ['Ancien thème'],
      finished: ['Navigation au clavier', 'Photo de profil'],
      silent: ['Import des contacts'],
      failed: ['Factures en double'],
      still: named(4),
      prs: 3,
    }),
  );
  assert.equal(column.since, 'Depuis hier soir');
  assert.deepEqual(
    column.lines.map((line) => [line.kind, line.title, line.fact, line.opens?.to]),
    [
      ['failed', 'Factures en double', 'CI en échec, son agent s’en occupe', 'subject'],
      ['silent', 'Import des contacts', 'Sans activité depuis 14 min', 'subject'],
      ['done', 'Navigation au clavier', 'PR fusionnée', 'subject'],
      ['done', 'Photo de profil', 'PR fusionnée', 'subject'],
      ['closed', 'Ancien thème', 'PR fermée', 'subject'],
      ['going', 'Prix avec taxe', 'En cours', 'subject'],
      [null, 'Trois PR ont bougé', 'Dans Aujourd’hui', 'pulls'],
      [null, 'Quatre n’ont pas bougé', null, 'subjects'],
    ],
  );
});

test('AC-4 · ten subjects by name, then more than three of a kind in one line', () => {
  for (const [count, expected] of [
    [0, 0],
    [4, 4],
    [10, 10],
    [11, 1],
  ])
    assert.equal(linesOf(scene({ finished: named(count) })).length, expected, String(count));

  const input = scene({
    failed: named(3, 'Échec'),
    silent: named(4, 'Muet'),
    finished: named(12),
    closed: named(4, 'Arrêt'),
    going: named(10, 'Travail'),
  });
  assert.deepEqual(lines(input), [
    'Échec 1 | CI en échec, son agent s’en occupe',
    'Échec 2 | CI en échec, son agent s’en occupe',
    'Échec 3 | CI en échec, son agent s’en occupe',
    'Quatre sans activité | Muet 1, Muet 2 et deux autres',
    'Douze ont fini | Sujet 1, Sujet 2 et dix autres',
    'Quatre s’arrêtent là | Arrêt 1, Arrêt 2 et deux autres',
    'Dix avancent | Travail 1, Travail 2 et huit autres',
  ]);
  assert.deepEqual(
    linesOf(input)
      .slice(3)
      .map(({ opens }) => [opens.title, opens.subjects.map((s) => s.name)]),
    [
      ['Sans activité', named(4, 'Muet')],
      ['Fini', named(12)],
      ['Arrêté', named(4, 'Arrêt')],
      ['Au travail', named(10, 'Travail')],
    ],
  );
  const [failed] = lines(scene({ failed: named(4), finished: named(7, 'Fini') }));
  assert.equal(failed, 'Quatre en échec | Sujet 1, Sujet 2 et deux autres');
  const eleven = scene({
    failed: named(3, 'E'),
    silent: named(3, 'M'),
    finished: named(3, 'F'),
    going: named(2, 'T'),
  });
  assert.equal(linesOf(eleven).length, 11);
});

test('AC-4 · the last one that moved comes first', () => {
  const titles = (input) => linesOf(input).map((line) => line.title);
  const input = reading(
    ['A', 'B', 'C'].map((id) => alone(id, 'finished')),
    [row('A', { last: 7 }), row('B', { last: 9 }), row('C', { last: 8 })],
  );
  assert.deepEqual(say(input), ['Depuis hier soir, B, C et A ont fini.']);
  assert.deepEqual(titles(input), ['B', 'C', 'A']);
  const going = reading([alone('A', 'going'), alone('B', asleep)], [row('A', { last: 2 }), row('B')]);
  assert.deepEqual(titles(going), ['A', 'B']);
  const workers = reading(
    [family(asleep, presents.finished, presents.finished), alone('B', 'finished')],
    [row('w1', { root: 'c1', last: 3 }), row('B', { last: 4 }), row('w2', { root: 'c1', last: 5 })],
  );
  assert.deepEqual(say(workers), ['Depuis hier soir, C1 et B ont fini.']);
});

test('AC-4 · the time of a line is the one of the last fact of its subject, or the last sign of a silent agent', () => {
  const timeOf = (value, ...rows) => linesOf(reading([family(asleep, value)], rows))[0].at;
  assert.equal(timeOf('finished', row('w1', { at: ago(9) })), ago(9));
  assert.equal(timeOf({}, row('c1', { last: 3, at: ago(8) }), row('w1', { last: 2, at: ago(9) })), ago(8));
  assert.equal(timeOf({}, row('c1', { last: 2, at: ago(9) }), row('w1', { last: 3, at: ago(8) })), ago(8));
  assert.equal(timeOf(presents.silent, row('w1', { at: ago(9) })), ago(14));
  assert.equal(timeOf({ activity: { tool: null, at: null, stalled: true } }, row('w1', { at: ago(9) })), null);
});

test('AC-3 · the third column shows the decisions, two of them above three, and each number opens what it counts', () => {
  for (const [count, title, shown, more] of [
    [1, 'J’ai tranché une question pour toi', 1, null],
    [3, 'J’ai tranché trois questions pour toi', 3, null],
    [4, 'J’ai tranché quatre questions pour toi', 2, 'Voir les deux autres'],
    [10, 'J’ai tranché dix questions pour toi', 2, 'Voir les huit autres'],
  ]) {
    const input = scene({ decided: count, proposals: 1 });
    const { decided } = opening(input).column;
    const { items } = input.decided;
    assert.deepEqual([plain(decided.title), decided.shown], [title, items.slice(0, shown)]);
    const others = { to: 'decided', decided: { proposals: 0, items: items.slice(shown) } };
    assert.deepEqual(decided.more, more && { text: more, opens: others });
    const all = { to: 'decided', decided: input.decided };
    assert.deepEqual(decided.title.filter((part) => typeof part !== 'string').map((part) => part.opens), [all]);
  }
  assert.equal(opening(scene()).column.decided, null);
});

/** Any change in place throws, so an older message cannot be rewritten unseen. */
function freeze(value) {
  if (value && typeof value === 'object' && !Object.isFrozen(value))
    Object.values(Object.freeze(value)).forEach(freeze);
  return value;
}
const at = (minutes, ...missions) => freeze(boardOf(missions, { at: later(minutes) }));
const asked = { raised: {}, visit: 1 };
/** A reading of the lists, for an opening. */
const listed = (lists, from = 1, more) => ({ ...lists, from, cursor: lists.moved.through, ...asked, ...more });
/** What a window tells from one board to the next. Its opening has nothing to tell. */
const follow = (first, ...boards) => {
  const quiet = listed({ board: first, moved: moves([]), decided: decide(0) });
  const { messages, ...told } = tell(undefined, asked, quiet, first);
  return boards.reduce((was, board) => freeze(tell(was, asked, quiet, board)), { ...told, messages: [] });
};
const messagesOf = ({ before, messages }) => [...before, ...messages].map(told);
const newsOf = (...boards) => messagesOf(follow(...boards));

test('AC-4 · a subject that ends or fails while the window is open is a new message, at its time', () => {
  const name = 'Filtres de recherche';
  const window = (before, after, overrides) => follow(at(0, alone(name, before)), at(5, alone(name, after, overrides)));
  for (const [change, before, after, expected] of [
    ['its PR is ready', 'going', ready, `${name} a fini, sa PR est prête à fusionner.`],
    ['its PR is merged', 'going', 'finished', `${name} a fini, sa PR est fusionnée.`],
    ['no PR', 'going', { ...asleep, state: 'resolved', fact: 'Finished' }, `${name} a fini.`],
    ['its PR is closed', 'going', 'closed', `${name} s’arrête là, sa PR est fermée.`],
    ['it is stopped', 'going', { ...asleep, state: 'resolved', fact: 'Stopped' }, `${name} s’arrête là.`],
    ['it fails', 'going', 'failed', `${name} est en échec, son agent s’en occupe.`],
    ['it fails after it finished', ready, 'stopped', `${name} est en échec, son agent est arrêté.`],
    ['it recovers and finishes', 'failed', ready, `${name} a fini, sa PR est prête à fusionner.`],
  ]) {
    const { messages } = window(before, after);
    assert.deepEqual(messages.map(told), [[expected]], change);
    const [message] = messages;
    assert.equal(message.at, later(5));
    assert.equal(message.opening, undefined);
    assert.equal(behind(message, name), name);
  }
  for (const [change, before, after, overrides] of [
    ['nothing changed', 'failed', 'failed'],
    ['it recovers', 'failed', 'going'],
    ['it goes silent', 'going', 'silent'],
    ['its PR is merged after it finished', ready, 'finished'],
    ['its request waits', 'going', 'failed', { decisions: ['q1'] }],
  ])
    assert.deepEqual(messagesOf(window(before, after, overrides)), [], change);
});

test('AC-4 · what a subject became while its request waited is told once it no longer waits', () => {
  const asking = { decisions: ['q1'] };
  for (const [present, sentence] of [
    ['finished', 'A a fini, sa PR est fusionnée.'],
    ['closed', 'A s’arrête là, sa PR est fermée.'],
    ['stopped', 'A est en échec, son agent est arrêté.'],
  ]) {
    const waiting = at(0, alone('A', present, asking));
    assert.deepEqual(newsOf(waiting, waiting), [], present);
    assert.deepEqual(newsOf(waiting, at(1, alone('A', present))), [[sentence]], present);
    const before = at(0, alone('A', 'going', asking));
    assert.deepEqual(newsOf(before, waiting, at(1, alone('A', present))), [[sentence]], present);
    const start = at(0, alone('A', 'going', asking), alone('B', 'going'));
    const other = at(1, alone('A', present, asking), alone('B', 'finished'));
    assert.deepEqual(newsOf(start, other), [['B a fini, sa PR est fusionnée.']], `${present}, another one ends`);
  }
});

test('AC-4 · a failure told before its subject asked is not told again after the answer', () => {
  const first = listed(scene({ failed: ['A', 'B'] }));
  const opened = tell(undefined, asked, first, first.board);
  const board = (overrides) => at(1, alone('A', 'failed', overrides), alone('B', 'failed'));
  const answered = [board({ decisions: ['q1'] }), board()].reduce((was, one) => freeze(tell(was, asked, first, one)), opened);
  assert.deepEqual(messagesOf(answered), [['A et B sont en échec, leurs agents s’en occupent.']]);
});

test('AC-4 · the PRs of a family are told together', () => {
  const start = at(0, family(asleep, {}, {}));
  const tell = (...workers) => newsOf(start, at(5, family(asleep, ...workers))).flat();
  const { finished } = presents;
  assert.deepEqual(tell(ready, ready), ['C1 a fini, ses PR sont prêtes à fusionner.']);
  assert.deepEqual(tell(finished, ready), ['C1 a fini, sa PR est prête à fusionner.']);
  assert.deepEqual(tell(finished, finished), ['C1 a fini, ses PR sont fusionnées.']);
  assert.deepEqual(tell(finished, closedPull), ['C1 a fini, sa PR est fusionnée.']);
  assert.deepEqual(tell(closedPull, closedPull), ['C1 s’arrête là, ses PR sont fermées.']);
});

test('AC-4 · a subject seen for the first time is not news, one that changes its id is', () => {
  const both = at(1, alone('A', 'finished'), alone('B', 'going'));
  assert.deepEqual(newsOf(at(0), both), []);
  assert.deepEqual(newsOf(at(0), both, at(2, alone('A', 'finished'), alone('B', 'failed'))), [
    ['B est en échec, son agent s’en occupe.'],
  ]);
  const ticketed = mission('A', [member('A', presents.finished)], { id: 'ticket:7' });
  assert.deepEqual(newsOf(at(0, alone('A', 'going')), at(1, ticketed)), [['A a fini, sa PR est fusionnée.']]);
});

test('AC-4 · a subject that ended and left the board at once is told by the lists, when they are as recent', () => {
  const through = (seq) => ({ seq, epoch: 'e', witness: 'w' + seq });
  const board = (minutes, seq, ...missions) =>
    freeze(boardOf(missions, { at: later(minutes) }, { feed: { cursor: through(seq) } }));
  const lists = (from, seq, ...threads) =>
    listed({ board: from, moved: moves(threads, { through: through(seq) }), decided: decide(0) });
  const ended = (last) => row('A', { last, state: 'resolved', resolution: 'merged', pr: pull(12, 'merged') });
  const [A, B] = [alone('A', 'going'), alone('B', 'going')];

  const start = board(0, 1, A, B);
  const first = lists(start, 1);
  const opened = freeze(tell(undefined, asked, first, start));
  const quiet = ['Deux sujets n’ont pas bougé.'];
  const without = board(5, 3, B);
  const waits = freeze(tell(opened, asked, first, without));
  assert.deepEqual(messagesOf(waits), [quiet], 'its row is not read yet');

  const late = lists(board(4, 2, B), 2, row('A', { last: 2, failed: true }));
  assert.deepEqual(messagesOf(tell(waits, asked, late, without)), [quiet], 'the lists are older than the board');
  const other = { ...lists(without, 3, ended(3)), cursor: { ...through(3), epoch: 'x' } };
  assert.deepEqual(messagesOf(tell(waits, asked, other, without)), [quiet], 'they are of another journal');
  const told = freeze(tell(waits, asked, lists(without, 3, ended(3)), without));
  assert.deepEqual(messagesOf(told), [quiet, ['A a fini, sa PR est fusionnée.']]);
  assert.equal(told.messages.at(-1).at, later(5));
  assert.equal(tell(told, asked, lists(without, 3, ended(3)), without), told, 'told once');
  assert.deepEqual(messagesOf(tell(told, asked, first, board(9, 4, B))), [quiet, ['A a fini, sa PR est fusionnée.']]);

  const back = board(9, 4, alone('A', 'finished'), B);
  assert.deepEqual(messagesOf(tell(waits, asked, first, back)), [quiet, ['A a fini, sa PR est fusionnée.']], 'it comes back ended');
  assert.deepEqual(messagesOf(tell(told, asked, first, back)), [quiet, ['A a fini, sa PR est fusionnée.']], 'it is not told again');

  const beyond = freeze(tell(undefined, asked, lists(without, 3, row('A', { last: 3 })), without));
  assert.deepEqual(messagesOf(beyond), [['Un sujet avance, un n’a pas bougé.']], 'the board never had it');
  const past = board(9, 4, B);
  assert.deepEqual(messagesOf(tell(beyond, asked, lists(past, 4, ended(4)), past))[1], ['A a fini, sa PR est fusionnée.']);

  const next = { ...lists(without, 3, ended(3)), raised: {}, visit: 2 };
  assert.deepEqual(messagesOf(tell(told, next, next, without)), [['Depuis hier soir, A a fini. Un autre n’a pas bougé.']]);
});

test('AC-4 · several news of one reading share one message, one sentence each, failures first', () => {
  const start = at(0, alone('A', 'going'), alone('B', 'going'), alone('C', 'going'));
  const both = at(2, alone('A', 'finished'), alone('B', 'failed'), alone('C', 'going'));
  const third = at(9, alone('A', 'finished'), alone('B', 'failed'), alone('C', ready));
  const first = ['B est en échec, son agent s’en occupe.', 'A a fini, sa PR est fusionnée.'];
  const window = follow(start, both, both, third);
  assert.deepEqual(messagesOf(window), [first, ['C a fini, sa PR est prête à fusionner.']]);
  assert.deepEqual(window.messages.map((message) => message.at), [later(2), later(9)]);
});

test('AC-4 · a message already told keeps its words', () => {
  const start = at(0, alone('A', 'going'));
  const failed = follow(start, at(1, alone('A', 'failed')));
  const goOn = (was, board) => tell(was, asked, null, board);
  assert.equal(goOn(failed, at(2, alone('A', 'failed', { name: 'Autre nom' }))), failed);
  const recovered = goOn(failed, at(2, alone('A', 'going', { name: 'Autre nom' })));
  assert.equal(recovered.messages, failed.messages);
  const finished = goOn(recovered, at(3, alone('A', 'finished', { name: 'Autre nom' })));
  assert.deepEqual(messagesOf(finished), [
    ['A est en échec, son agent s’en occupe.'],
    ['Autre nom a fini, sa PR est fusionnée.'],
  ]);
  assert.equal(finished.messages[0], failed.messages[0]);
});

test('AC-4 · a state that flickers is told once, and again after another one', () => {
  const A = (present) => at(1, alone('A', present), alone('B', 'going'));
  const goOn = (was, board) => tell(was, asked, null, board);
  const failure = ['A est en échec, son agent s’en occupe.'];
  const once = follow(A('going'), A('failed'), A('going'), A('failed'));
  assert.deepEqual(messagesOf(once), [failure]);
  assert.deepEqual(messagesOf(goOn(goOn(once, A(ready)), A('failed'))), [
    failure,
    ['A a fini, sa PR est prête à fusionner.'],
    failure,
  ]);
  const other = goOn(once, at(4, alone('A', 'going'), alone('B', 'finished')));
  assert.equal(goOn(other, A('failed')).messages, other.messages);
});

test('AC-4 · an opening that comes back takes the place of what came without any action of the owner', () => {
  const words = ['Depuis hier soir, A a fini. Un autre avance.'];
  const failure = ['B est en échec, son agent s’en occupe.'];
  const again = ['B est en échec, son agent s’en occupe. Un autre n’a pas bougé.'];
  const first = listed(scene({ finished: ['A'], going: ['B'] }));
  const opened = freeze(tell(undefined, asked, first, first.board));
  assert.deepEqual([messagesOf(opened), opened.whole, opened.reading], [[words], true, first]);
  const board = at(5, alone('A', 'finished'), alone('B', 'failed'));
  const follows = (was) => freeze(tell(was, asked, first, board));
  assert.deepEqual(messagesOf(follows(opened)), [words, failure]);

  const back = { raised: {}, visit: 2 };
  const next = listed({ ...scene({ failed: ['B'], still: ['A'] }), board: at(40, alone('A', 'going'), alone('B', 'failed')) }, 1, back);
  const after = (was) => freeze(tell(was, back, next, next.board));
  assert.deepEqual(messagesOf(after(follows(opened))), [again]);
  const on = tell(after(follows(opened)), back, next, at(50, alone('A', 'finished'), alone('B', 'failed')));
  assert.deepEqual(on.messages.map(({ nth }) => nth), [2, 3], 'a rank is given once, even when its message goes');
  assert.deepEqual(messagesOf(after(follows(act(opened)))), [words, again]);
  const all = after(act(follows(opened)));
  assert.deepEqual([all.before.map(told), all.messages.map(told)], [[words, failure], [again]]);
  assert.deepEqual([all.acted, all.reading], [false, next]);
  assert.deepEqual([...all.before, ...all.messages].map(({ nth }) => nth), [0, 1, 2], 'two of them can have the same time');
  assert.deepEqual(messagesOf(tell(all, { raised: {}, visit: 3 }, next, next.board)), [words, failure, again], 'its reading is not there yet');
});

test('AC-4 · an opening takes the place of the news of a subject whose mission has another id since', () => {
  const at = (minutes, ...missions) => freeze(boardOf(missions, { at: later(minutes) }));
  const [B, ticket] = [alone('B', 'going'), { id: 'ticket:7' }];
  const end = { state: 'resolved', resolution: 'merged', pr: pull(12, 'merged') };
  const both = (present) => ({ ...family(presents[present], presents[present]), ...ticket });
  for (const [change, going, finished, after, moved, name] of [
    ['it left the board', alone('A', 'going', ticket), alone('A', 'finished', ticket), [], row('A', end), 'A'],
    ['it got a ticket', alone('A', 'going'), alone('A', 'finished'), [alone('A', 'finished', ticket)], row('A', end), 'A'],
    ['one of its agents moved', both('going'), both('finished'), [], row('w1', { ...end, root: 'c1' }), 'W1'],
  ]) {
    const start = at(0, going, B);
    const quiet = listed({ board: start, moved: moves([]), decided: decide(0) });
    const news = freeze(tell(tell(undefined, asked, quiet, start), asked, quiet, at(5, finished, B)));
    assert.equal(news.messages.length, 2, change);
    const board = at(90, ...after, B);
    const next = listed({ board, moved: moves([moved]), decided: decide(0) }, 1, { raised: {}, visit: 2 });
    const words = `Depuis hier soir, ${name} a fini. Un autre n’a pas bougé.`;
    assert.deepEqual(messagesOf(tell(news, next, next, board)), [[words]], change);
  }
});

test('AC-6 · an opening that comes back is quiet only after the interval last told', () => {
  let visit = 0;
  /** The next opening, on a reading of what moved after `from`. */
  const next = (was, from, spec) => {
    const reading = listed(scene(spec), from, { raised: {}, visit: ++visit });
    return freeze(tell(was, reading, reading, reading.board));
  };
  const quiet = { going: ['A'] };
  const words = ['Un sujet avance.'];
  const first = next(undefined, 1, quiet);
  assert.deepEqual(messagesOf(first), [words]);

  const again = next(first, 1, quiet);
  assert.deepEqual([messagesOf(again), again.whole], [[words], true], 'it was not marked');
  const failed = next(act(first), 1, quiet);
  assert.deepEqual([messagesOf(failed), failed.whole], [[words, words], true], 'its mark failed');

  const marked = next(act(first), 2, quiet);
  assert.deepEqual([messagesOf(marked), marked.messages, marked.whole], [[words], [], false]);
  const still = next(marked, 2, quiet);
  assert.deepEqual([still.messages, still.whole], [[], false], 'nothing ended since the mark');
  const cut = next(marked, 2, { ...quiet, more: true });
  assert.deepEqual([cut.messages.length, cut.whole], [1, true], 'the rest comes after its mark');

  const elsewhere = next(first, 2, quiet);
  assert.deepEqual(messagesOf(elsewhere), [words], 'nothing takes the place of what the owner did not act on');
  assert.deepEqual(messagesOf(next(elsewhere, 2, { finished: ['A'] })), [['Depuis hier soir, A a fini.']]);
});

test('AC-4 · news that no opening tells stay, until one does', () => {
  const first = listed({ board: at(0, alone('A', 'going'), alone('B', 'going')), moved: moves([]), decided: decide(0) });
  const both = at(5, alone('A', ready), alone('B', 'finished'));
  const seen = freeze(tell(act(tell(undefined, asked, first, first.board)), asked, first, both));
  const calm = ['Deux sujets n’ont pas bougé.'];
  const [A, B] = ['A a fini, sa PR est prête à fusionner.', 'B a fini, sa PR est fusionnée.'];
  assert.deepEqual(messagesOf(seen), [calm, [A, B]]);
  const reopen = (was, threads, from, visit) => {
    const reading = listed({ board: both, moved: moves(threads), decided: decide(0) }, from, { raised: {}, visit });
    return freeze(tell(was, reading, reading, both));
  };
  const silent = reopen(seen, [], 2, 2);
  assert.deepEqual([messagesOf(silent), silent.messages], [[calm, [A, B]], []], 'the journal does not know that they ended');
  const one = reopen(silent, [row('B')], 2, 3);
  assert.deepEqual(messagesOf(one), [calm, [A], ['Depuis hier soir, B a fini. Un autre n’a pas bougé.']]);
  assert.deepEqual([...one.before, ...one.messages].map(({ nth }) => nth), [0, 1, 2]);
  assert.equal(messagesOf(reopen(act(one), [row('A')], 3, 4)).length, 4, 'what the owner had read stays');
});

test('AC-4 · the request that comes back during a visit keeps the words, unless the owner did something', () => {
  const first = listed(scene({ finished: ['A'], going: ['B'] }));
  const opened = freeze(tell(undefined, asked, first, first.board));
  const again = { raised: {}, visit: 1 };
  const next = listed(scene({ failed: ['B'], still: ['A'] }), 1, again);
  const back = tell(opened, again, next, first.board);
  assert.deepEqual([back.messages, back.reading, back.raised], [opened.messages, first, again.raised]);
  assert.equal(tell(back, again, next, first.board), back);
  const acted = freeze(act(opened));
  assert.equal(tell(acted, again, first, first.board), acted, 'an opening waits for a reading of its own');
  assert.equal(tell(acted, again, next, first.board).reading, next);
});

test('AC-4 · the news start from the board of the reading, so nothing is lost before the words show', () => {
  const reading = listed({ board: at(0, alone('A', 'going')), moved: moves([]), decided: decide(0) });
  const later1 = tell(tell(undefined, asked, reading, reading.board), asked, reading, at(5, alone('A', 'finished')));
  assert.deepEqual(messagesOf(later1), [['Un sujet n’a pas bougé.'], ['A a fini, sa PR est fusionnée.']]);
});

test('AC-6 · after a mark, what this opening showed stays in the third column with what moved since', () => {
  const shown = listed(scene({ finished: ['A'], going: ['B'], prs: 3, deleted: 1, decided: 2, proposals: 1, gap: true }));
  const board = boardOf([alone('A', 'finished'), alone('B', 'failed'), alone('C', 'going')]);
  const since = (from, more) =>
    listed({ board, moved: moves([row('B', { last: 200 })], { since: saturdayMorning, prs: 1, deleted: 2 }), ...more }, from);
  const one = keep(undefined, shown);
  assert.deepEqual(one, { last: shown });
  const same = listed(scene({ finished: ['A', 'B'] }));
  assert.deepEqual(keep(one, same), { last: same, closed: undefined }, 'the same interval, read again');

  const marked = keep(one, since(2, { decided: { proposals: 1, items: [decision('q1'), decision('q9')] } }));
  const last = since(2, {
    moved: moves([row('B', { last: 200, at: ago(5) }), row('C', { last: 199 })], { since: saturdayMorning, prs: 1, deleted: 2 }),
    decided: { proposals: 1, items: [decision('q1'), decision('q9')] },
  });
  const { column } = presentOf(keep(marked, last), board);
  assert.deepEqual(
    column.lines.map((line) => [line.title, line.fact].filter(Boolean).join(' | ')),
    [
      'B | CI en échec, son agent s’en occupe',
      'A | PR fusionnée',
      'C | En cours',
      'Au moins trois PR ont bougé | Dans Aujourd’hui',
      'Au moins deux ont été rangés',
      'Une partie de l’historique manque',
    ],
  );
  assert.equal(column.lines[0].at, ago(5), 'the last fact, not the one that was marked');
  assert.deepEqual([column.since, column.raised], ['Depuis hier soir', asked.raised]);
  assert.deepEqual(column.decided.shown.map(({ id }) => id), ['q0', 'q1', 'q9']);
  const [opens] = column.decided.title.flatMap((part) => part.opens ?? []);
  assert.equal(opens.decided.proposals, 1, 'one of them can be in both intervals');
  assert.equal(keep(marked, last).closed.decided.proposals, 1, 'counted once, however often it is read');

  const reopened = listed(scene({}), 2, { raised: {} });
  assert.deepEqual(keep(marked, reopened), { last: reopened }, 'the next opening shows its own interval');
});

test('AC-6 · a count of two readings is the least there is, since one of them can be in both', () => {
  /** The column once a mark has closed the first reading. */
  const after = (one, other) => {
    const [first, last] = [listed(scene(one)), listed(scene(other), 2)];
    const { lines, decided } = presentOf(keep(keep(undefined, first), last), last.board).column;
    return [...lines.map(({ title }) => title), ...(decided ? [plain(decided.title)] : [])];
  };
  for (const [one, other, expected] of [
    [{ prs: 3 }, { prs: 1 }, 'Au moins trois PR ont bougé'],
    [{ prs: 1 }, { prs: 1 }, 'Au moins une PR a bougé'],
    [{ prs: 3 }, {}, 'Trois PR ont bougé'],
    [{}, { prs: 1 }, 'Une PR a bougé'],
    [{ deleted: 1 }, { deleted: 2 }, 'Au moins deux ont été rangés'],
    [{ deleted: 1 }, { deleted: 1 }, 'Au moins un a été rangé'],
    [{ deleted: 1 }, {}, 'Un a été rangé'],
    [{ proposals: 4 }, { proposals: 2 }, 'J’ai trié au moins quatre propositions pour toi'],
    [{ proposals: 1 }, { proposals: 1 }, 'J’ai trié au moins une proposition pour toi'],
    [{}, { proposals: 2 }, 'J’ai trié deux propositions pour toi'],
  ])
    assert.deepEqual(after(one, other), [expected]);

  const counts = [{ prs: 2, deleted: 1, proposals: 1 }, { prs: 1, deleted: 1, proposals: 1 }, {}];
  const readings = counts.map((spec, i) => listed(scene(spec), i + 1));
  const { column } = presentOf(readings.reduce(keep, undefined), readings[2].board);
  assert.deepEqual(
    [...column.lines.map(({ title }) => title), plain(column.decided.title)],
    ['Au moins deux PR ont bougé', 'Au moins un a été rangé', 'J’ai trié au moins une proposition pour toi'],
    'a later mark does not forget it',
  );
});

test('AC-4 · nothing moves under the pointer: words follow in place, a new line waits', () => {
  const column = (spec) => freeze(opening(scene(spec)).column);
  const titles = (value) => value.lines.map((line) => [line.title, line.kind]);
  const shown = column({ finished: ['A'], going: ['B', 'C'], decided: 1 });
  const next = column({ failed: ['C', 'D'], finished: ['B', 'A'], decided: 2 });
  const held = hold(shown, next);
  assert.deepEqual(titles(held), [
    ['A', 'done'],
    ['B', 'done'],
    ['C', 'failed'],
  ]);
  assert.equal(held.lines[2].fact, 'CI en échec, son agent s’en occupe');
  assert.equal(held.decided, shown.decided);
  assert.deepEqual(titles(hold(shown, column({ finished: ['A'] }))), titles(shown));

  const counted = hold(
    column({ going: named(11), still: ['B'], prs: 1, deleted: 1 }),
    column({ going: named(12), still: named(2, 'B'), prs: 3, deleted: 2 }),
  );
  assert.deepEqual(
    counted.lines.map((line) => line.title),
    ['Douze avancent', 'Trois PR ont bougé', 'Deux n’ont pas bougé', 'Deux ont été rangés'],
  );

  const back = { ...next, raised: {} };
  assert.equal(hold({ ...shown, raised: {} }, back), back, 'the next opening comes whole');
  assert.equal(hold(column({}), next), next, 'nothing has no place to keep');
  assert.deepEqual(hold(column({ decided: 1 }), next).lines, [], 'a decision keeps its place, under no line');
});

test('AC-6 · an action from an earlier reading never marks newer news as acted', () => {
  const first = listed(scene({ finished: ['A'], going: ['B'] }));
  const opened = tell(undefined, { raised: first.raised, visit: first.visit }, first, first.board);
  assert.equal(opened.messages.length, 1);
  const laterBoard = scene({ finished: ['A', 'B'] }).board;
  const withNews = tell(opened, { raised: first.raised, visit: first.visit }, first, laterBoard);
  assert.equal(withNews.messages.length, 2);
  const through = opened.messages[0].nth + 1;
  const marked = act(withNews, through);
  assert.equal(marked.had, through, 'only what was told when the action started is covered');
  assert.ok(withNews.messages[1].nth >= marked.had, 'newer news stays unread for the next opening');
});

test('AC-6 · a waiting mission with moved rows withholds marking until its request clears', () => {
  const waitingBoard = boardOf([
    alone('A', 'finished', { decisions: [{ id: 'q1', kind: 'question' }] }),
    alone('B', 'going'),
  ]);
  const reading = listed({
    board: waitingBoard,
    moved: moves([row('A', { last: 10, state: 'resolved', resolution: 'merged' }), row('B', { last: 9 })]),
    decided: decide(0),
  });
  const opened = tell(undefined, { raised: reading.raised, visit: reading.visit }, reading, waitingBoard);
  assert.equal(opened.withheld, true, 'withheld while A still waits');
  assert.equal(opened.whole, false, 'cannot be marked whole while A is withheld');
  const clearedBoard = boardOf([alone('A', 'finished'), alone('B', 'going')]);
  const cleared = tell(opened, { raised: reading.raised, visit: reading.visit }, reading, clearedBoard);
  assert.equal(cleared.withheld, false, 'cleared once A is no longer waiting and its finish is told');
  assert.deepEqual(messagesOf(cleared).at(-1), ['A a fini, sa PR est fusionnée.']);
});

test('AC-6 · unheld PRs keep their list when the daemon names them, even when open', () => {
  const endedPull = { url: 'https://github.com/demo/api/pull/42', subject: 'demo/api#42', at: ago(5) };
  const input = {
    board: boardOf([]),
    moved: moves([], { prs: 1, pulls: [endedPull] }),
    decided: decide(0),
  };
  const result = opening(input);
  const part = result.message.paragraphs[0][0][0];
  assert.deepEqual(part.opens, { to: 'pulls', pulls: [endedPull] });
  const openBoard = boardOf([], {
    prs: {
      total: 1,
      read: 1,
      requests: [],
      groups: [{ key: 'open', items: [{ repo: 'demo/api', number: 42, title: 'Open', url: endedPull.url }] }],
    },
  });
  const openResult = opening({ ...input, board: openBoard });
  assert.deepEqual(openResult.message.paragraphs[0][0][0].opens, { to: 'pulls', pulls: [endedPull] });
});
