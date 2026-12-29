import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { changes, mistakes, refusal, slugOf, troubleOf, written } from '../src/line.ts';
import { factText, fails, say, span, stations } from '../src/factory.ts';

const daemon = (file) => readFileSync(new URL('../../../crates/fleet/src/daemon/' + file, import.meta.url), 'utf8');
/** The part of a file from one item to the next one. */
const part = (file, from, to) => {
  const source = daemon(file);
  const start = source.indexOf(from);
  assert.ok(start >= 0, `« ${from} » has left ${file}`);
  const end = to ? source.indexOf(to, start) : source.length;
  assert.ok(end > start, `« ${to} » has left ${file}`);
  return source.slice(start, end);
};
/** The sentences of a Rust source: its texts with a space. A line that ends with a backslash goes on. */
const sentences = (source) =>
  [...source.replace(/^\s*\/\/.*$/gm, '').matchAll(/"((?:[^"\\]|\\.)*)"/gs)]
    .map(([, text]) => text.replace(/\\\n\s*/g, ''))
    .filter((text) => text.includes(' '));

test('every sentence of the daemon about an order has its French words', () => {
  const written = [
    ...sentences(part('orders.rs', '    fn summary(', '    /// One order in full')),
    ...sentences(part('orders.rs', '\nfn next(', '\n}\n')),
    ...sentences(part('orders/judge.rs', '\nfn checks(', '\npub fn judge(')),
    ...sentences(part('orders/review.rs', '\npub fn turn(', '\n/// What the last review of each axis')),
    ...sentences(part('orders/drive.rs', '\npub fn stalled(', '\n}\n')),
  ];
  // They only join others, or stand inside one.
  const pieces = [', ', '{woken} times', '{}: {}', '{}: {why}', '{action}; its PR was not read: {why}', 'no reason given', '; look first at {}', '{} {says}', '`fleet order abandon {} --reason <text>`, then start it again', '{why}. Mend it, then `fleet order retry <id>`'];
  // What stands in the place of each value.
  const filled = (text) =>
    text
      .replace('merge {} on GitHub{look}', 'merge https://github.com/acme/web/pull/7 on GitHub')
      .replace('woken {times}', 'woken 3 times')
      .replace('takes {}', 'takes https://github.com/acme/web/pull/7')
      .replace(/the (?:\{\}) (?=review)|(?<=\{\} |last )\{\}(?= review)/g, (found) => (found.startsWith('the') ? 'the logic ' : 'logic'))
      .replace(/: \{(?:work|abandon|why)?\}$/, ': checks.required: missing')
      .replace(/for \{work\}$/, 'for checks.required: missing')
      .replace(/^its thread (failed|is \w+): .*$/, 'its thread $1: do this')
      .replace(/\{\w*\}/g, '3');
  const seen = written.filter((text) => !pieces.includes(text));
  assert.ok(seen.length > 35, String(seen.length));
  const left = seen
    .map((text) => (/^(?:failed|was skipped|is among|has not run|runs)/.test(text) ? `build ${text}` : filled(text)))
    .filter((text) => say(text) === text);
  assert.deepEqual(left, []);
});

test('a refusal of what the window asks has its French words', () => {
  const written = [
    ...sentences(part('orders.rs', '    pub async fn start(', '    fn started(')),
    ...sentences(part('orders.rs', '    pub async fn retry(', '\n    }\n')),
    ...sentences(part('orders.rs', '    pub fn abandon(', '\n    }\n')),
    ...sentences(part('orders/study.rs', '    fn study(', '    /// What the script is told')).filter((text) => /refused/.test(text)),
    ...sentences(part('orders/study.rs', '    pub(super) fn study_now(', '    async fn carry(')).filter((text) => /refused/.test(text)),
  ].filter((text) => !/^the order closed while/.test(text));
  assert.ok(written.length >= 6, String(written.length));
  const left = written.map((text) => text.replace(/\{\w*\}/g, '3')).filter((text) => refusal(text) === text);
  assert.deepEqual(left, []);
  assert.equal(refusal('thread start refused: web/export is already a live thread (web-1)'), 'Un agent porte déjà ce nom. Choisis-en un autre');
  assert.match(refusal('thread start refused: web/export is held by resolved thread web-1 (merged): start it under another slug'), /^Un agent porte déjà ce nom/);
  assert.match(refusal('order web-1 is recorded, but its thread did not start: no worktree; see `fleet order show web-1`'), /^L’ordre est enregistré.* : no worktree\./);
  assert.equal(refusal('order workflow refused: the line of web changed since it was read: read it again'), 'Cette ligne a changé entre-temps');
});

const plain = { threatAlways: false, keep: [], reviewers: [], wakes: null, steps: [], guidance: [], dismissed: [] };

test('a line is compared part by part, and its mistakes are said before it is sent', () => {
  assert.deepEqual(changes(plain, plain, 3), []);
  assert.deepEqual(changes(plain, { ...plain, wakes: 1, keep: ['db'] }, 3), [
    { what: 'Noms réservés', before: '(rien)', after: 'db' },
    { what: 'Fleet t’appelle', before: 'après 3 réveils sans résultat', after: 'après 1 réveil sans résultat' },
  ]);
  assert.equal(changes(plain, { ...plain, keep: ['(rien)'] }, 3).length, 1);
  assert.deepEqual(mistakes(plain), []);
  assert.equal(mistakes({ ...plain, keep: ['a/b', 'Db', 'db'], steps: [{ name: 'x', ask: '' }], guidance: ['y'.repeat(301)] }).length, 4);
  assert.equal(mistakes({ ...plain, guidance: ['npm\tci'] }).length, 1);
  assert.deepEqual(written({ ...plain, keep: ' db \n\n', guidance: '', steps: [{ name: ' ', ask: '' }] }, []), { ...plain, keep: ['db'] });
});

test('every trouble that the daemon counts has its French words', () => {
  const kinds = [...part('orders/lessons.rs', '    fn kind(&self)', '    fn value(').matchAll(/=> "(\w+)"/g)].map(([, kind]) => kind);
  assert.ok(kinds.length >= 5);
  for (const kind of kinds) assert.notEqual(troubleOf({ id: 'x', kind, value: 'y' }), 'x', kind);
});

test('the name of an order comes from its request, within what Fleet takes', () => {
  assert.equal(slugOf('## Réparer l’export : CSV\nplus'), 'reparer-l-export-csv');
  assert.equal(slugOf('2 bugs'), '2-bugs');
  assert.equal(slugOf('…'), '');
  assert.ok(slugOf('anticonstitutionnellement anticonstitutionnellement').length <= 30);
});

test('a sentence inside another one is said in French too', () => {
  assert.equal(
    say('sleeps until Fleet wakes it for checks.required: build, test failed'),
    'En veille. Fleet le réveillera pour ceci : contrôles de GitHub : build, test en échec',
  );
  assert.equal(
    say('the threat review failed 2 times: no space left. Mend it, then `fleet order retry web-1`'),
    'La relecture de sécurité a échoué 2 fois : no space left. Corrige la cause, puis relance les relectures',
  );
  assert.equal(
    say('its agent writes the plan; its PR was not read: gh: HTTP 502'),
    'Écrit le plan. Sa PR n’a pas pu être lue : gh: HTTP 502',
  );
  assert.match(say('its agent was woken once and brought nothing new: look at its thread, then `fleet order retry x`'), /réveillé une fois/);
  assert.equal(say('something new'), 'something new');
});

test('a piece that failed is told from one that is only to come', () => {
  const piece = (why, state = 'missing') => ({ name: 'checks.required', state, why });
  assert.ok(fails(piece('build failed')));
  assert.ok(fails(piece('round 1 of the logic review has 2 blocking: fix')));
  assert.ok(!fails(piece('the branch has no PR')));
  assert.ok(!fails(piece('build failed', 'waiting')));
});

test('the line shows where an order is, was stopped or ended', () => {
  const order = (phase, ...steps) => ({
    phase, closedAt: ['delivered', 'abandoned'].includes(phase) ? 1 : null, evidence: [{ name: 'review.new', state: 'missing' }],
    tally: { ms: {} }, steps: ['admitted', ...steps].map((phase) => ({ phase, at: 0 })),
  });
  const states = (one) => stations(one).map(({ state }) => state);
  assert.deepEqual(states(order('building', 'planning', 'building')), ['done', 'now', 'next', 'next', 'next']);
  // Back to its checks after a new push.
  assert.deepEqual(states(order('checking', 'planning', 'building', 'reviewing', 'checking')), ['done', 'done', 'now', 'next', 'next']);
  assert.deepEqual(states(order('abandoned', 'planning', 'building', 'abandoned')), ['done', 'stopped', 'next', 'next', 'next']);
  assert.deepEqual(states(order('delivered', 'planning', 'delivered')), ['done', 'done', 'done', 'done', 'done']);
  // A recipe can ask for more than this window knows.
  assert.equal(stations(order('planning', 'planning'))[3].pieces[0].name, 'review.new');
});

test('lengths and facts are said in words', () => {
  const minutes = (n) => span(n * 60_000);
  assert.deepEqual([minutes(0), minutes(5), minutes(60), minutes(125), minutes(1440), minutes(1620)], [
    'moins d’une minute', '5 min', '1 h', '2 h 05', '1 j', '1 j 3 h',
  ]);
  assert.equal(factText({ kind: 'review_end', by: 'daemon', at: 0, axis: 'threat', round: 2, status: 'void' }), 'Relecture de sécurité sans résultat, tour 2');
  assert.equal(factText({ kind: 'plan', by: 'daemon', at: 0, phase: 'building' }), 'Plan remis · Code');
});
